use crate::companion::{
    self, CurlDownloader, Downloader, Env, MsgSink, OsSpawner, Policy, PrepErrorKind, Services,
    Spawner, Supervise, SupervisorMsg, SystemEnv, spawn_supervisor,
};
use crate::config::{Config, ConfigIssue};
use crate::diagnose::{Diagnosis, Facts, JavaStatus, XboxAuth, diagnose};
use crate::events::{LogEvent, LogLevel, Source, parse_line};
use crate::floodgate::{BedrockData, FloodgateKey};
use crate::identity::{self, IdentityError};
use crate::secret::{self, SecretStore};
use crate::session::{
    Clock, CompanionState, ConnectionLog, LogEntry, Player, SessionState, SignInPrompt, Status,
    SystemClock,
};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

pub const XBOX_GATE_TIMEOUT_MS: u64 = 120_000;
pub const XBOX_FATAL_EXITS: &[(i32, &str)] = &[
    (2, "bad configuration or arguments"),
    (
        4,
        "the Xbox account cannot be used (age verification, no Xbox profile, region or child account)",
    ),
];
pub const XBOX_SETUP_TIMEOUT_MS: u64 = 15 * 60 * 1000;

pub trait HostCallbacks: Send + Sync {
    fn state_changed(&self, _state: &SessionState) {}
    fn player_joined(&self, _player: &Player) {}
    fn player_left(&self, _player: &Player) {}
    fn log_entry(&self, _entry: &LogEntry) {}
}

pub struct NoCallbacks;

impl HostCallbacks for NoCallbacks {}

#[derive(Clone)]
pub struct BridgeServices {
    pub spawner: Arc<dyn Spawner>,
    pub downloader: Arc<dyn Downloader>,
    pub env: Arc<dyn Env>,
    pub clock: Arc<dyn Clock>,
    pub secrets: Option<Arc<dyn SecretStore>>,
    pub poll_ms: u64,
}

impl BridgeServices {
    pub fn system() -> BridgeServices {
        BridgeServices {
            spawner: Arc::new(OsSpawner),
            downloader: Arc::new(CurlDownloader),
            env: Arc::new(SystemEnv),
            clock: Arc::new(SystemClock),
            secrets: None,
            poll_ms: 100,
        }
    }

    fn companion(&self) -> Services {
        Services {
            spawner: self.spawner.clone(),
            downloader: self.downloader.clone(),
            env: self.env.clone(),
        }
    }
}

#[derive(Debug)]
pub enum BridgeError {
    Disabled,
    InvalidConfig(Vec<ConfigIssue>),
    ThreadSpawn(String),
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BridgeError::Disabled => f.write_str("the Bedrock bridge is disabled in the settings"),
            BridgeError::InvalidConfig(issues) => {
                let list: Vec<String> = issues
                    .iter()
                    .map(|i| format!("{}: {}", i.field, i.message))
                    .collect();
                write!(f, "invalid Bedrock bridge settings: {}", list.join("; "))
            }
            BridgeError::ThreadSpawn(e) => write!(f, "cannot start a thread: {e}"),
        }
    }
}

impl std::error::Error for BridgeError {}

#[derive(Debug)]
pub enum SignInError {
    Disabled,
    Busy,
    Prepare(String),
    Spawn(String),
    Failed { code: i32 },
    TimedOut,
}

impl std::fmt::Display for SignInError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SignInError::Disabled => f.write_str("the Xbox broadcaster is disabled"),
            SignInError::Busy => {
                f.write_str("the bridge is running and asks for the sign-in itself")
            }
            SignInError::Prepare(e) => write!(f, "cannot prepare the sign-in: {e}"),
            SignInError::Spawn(e) => write!(f, "cannot start the broadcaster: {e}"),
            SignInError::Failed { code } => write!(f, "the sign-in ended with exit code {code}"),
            SignInError::TimedOut => f.write_str("the sign-in was not completed in time"),
        }
    }
}

impl std::error::Error for SignInError {}

enum Notice {
    State(SessionState),
    Joined(Player),
    Left(Player),
    Log(LogEntry),
}

struct Inner {
    wanted: bool,
    ever_started: bool,
    state: SessionState,
    geyser: CompanionState,
    xbox: CompanionState,
    log: ConnectionLog,
    players: Vec<Player>,
    facts: Facts,
    restarts: u32,
    started_at: Option<u64>,
    geyser_version: Option<String>,
}

struct Shared {
    config: Config,
    services: BridgeServices,
    host: Arc<dyn HostCallbacks>,
    inner: Mutex<Inner>,
}

fn lock(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn derive_state(i: &Inner, cfg: &Config) -> SessionState {
    if !i.wanted {
        return if i.ever_started {
            SessionState::Stopped
        } else {
            SessionState::Off
        };
    }
    let degraded = |reason: &str| SessionState::Degraded {
        reason: reason.to_string(),
    };
    match i.facts.java {
        JavaStatus::Missing => return degraded("No Java runtime found"),
        JavaStatus::TooOld { major, minimum } => {
            return SessionState::Degraded {
                reason: format!("Java {major} is too old, {minimum} needed"),
            };
        }
        _ => {}
    }
    if let CompanionState::GaveUp { reason } = &i.geyser {
        return SessionState::Degraded {
            reason: reason.clone(),
        };
    }
    if !i.facts.geyser_ready {
        return if matches!(i.geyser, CompanionState::Backoff { .. }) {
            degraded("Geyser stopped, restarting")
        } else {
            SessionState::Starting
        };
    }
    if cfg.xbox_enabled {
        if i.facts.broadcaster_missing {
            return degraded("The Xbox broadcaster program is not installed");
        }
        if matches!(i.xbox, CompanionState::GaveUp { .. }) {
            return degraded("The Xbox friends broadcaster stopped");
        }
        match i.facts.xbox_auth {
            XboxAuth::SignInRequired { .. } => return degraded("Xbox sign-in required"),
            XboxAuth::Expired { .. } => return degraded("Xbox sign-in expired"),
            _ => {}
        }
        if i.facts.xbox_age_verification {
            return degraded("Xbox account needs age verification");
        }
        if i.facts.xbox_session_error.is_some() {
            return degraded("Xbox session update failed");
        }
    }
    if i.facts.java_unreachable {
        return degraded("The Java world is not reachable");
    }
    SessionState::Running {
        players: i.players.len() as u32,
    }
}

impl Shared {
    fn with_inner<R>(&self, f: impl FnOnce(&mut Inner, &mut Vec<Notice>, u64) -> R) -> R {
        let now = self.services.clock.now_ms();
        let mut notices = Vec::new();
        let result = {
            let mut inner = lock(&self.inner);
            let r = f(&mut inner, &mut notices, now);
            let new_state = derive_state(&inner, &self.config);
            if new_state != inner.state {
                inner.state = new_state.clone();
                notices.push(Notice::State(new_state));
            }
            r
        };
        for n in notices {
            match n {
                Notice::State(s) => self.host.state_changed(&s),
                Notice::Joined(p) => self.host.player_joined(&p),
                Notice::Left(p) => self.host.player_left(&p),
                Notice::Log(e) => self.host.log_entry(&e),
            }
        }
        result
    }

    fn log(&self, source: Source, level: LogLevel, message: &str) {
        self.with_inner(|i, n, now| push_log(i, n, now, source, level, message));
    }

    fn handle_line(&self, source: Source, raw: &str) {
        let (level, event, text) = parse_line(source, raw);
        let debug = self.config.debug;
        self.with_inner(|i, n, now| {
            let repeat = matches!(event, LogEvent::XboxSessionPublished { .. })
                && i.facts.xbox_session_since_ms.is_some();
            let quiet = repeat || (level == LogLevel::Debug && !debug) || text.is_empty();
            if !quiet {
                push_log(i, n, now, source, level, &text);
            }
            i.facts.apply(&event, now);
            match &event {
                LogEvent::GeyserReady => i.geyser = CompanionState::Running,
                LogEvent::XboxSessionPublished { .. } => i.xbox = CompanionState::Running,
                LogEvent::PlayerJoinedJava { name, java_name } => {
                    i.players.retain(|p| p.java_name != *java_name);
                    let player = Player {
                        bedrock_name: name.clone(),
                        java_name: java_name.clone(),
                        xuid: None,
                        uuid: None,
                        device_os: None,
                        language: None,
                        ping_ms: None,
                        joined_at_ms: now,
                    };
                    i.players.push(player.clone());
                    n.push(Notice::Joined(player));
                }
                LogEvent::PlayerLeft { name, .. } => {
                    if let Some(pos) = i
                        .players
                        .iter()
                        .position(|p| p.bedrock_name == *name || p.java_name == *name)
                    {
                        let gone = i.players.remove(pos);
                        n.push(Notice::Left(gone));
                    }
                }
                _ => {}
            }
        });
    }

    fn handle_msg(&self, source: Source, msg: SupervisorMsg) {
        if let SupervisorMsg::Line(l) = &msg {
            self.handle_line(source, l);
            return;
        }
        self.with_inner(|i, n, now| {
            let set = |i: &mut Inner, st: CompanionState| match source {
                Source::Xbox => i.xbox = st,
                _ => i.geyser = st,
            };
            let name = match source {
                Source::Xbox => "Xbox broadcaster",
                _ => "Geyser",
            };
            match msg {
                SupervisorMsg::Preparing => set(i, CompanionState::Preparing),
                SupervisorMsg::Prepared {
                    jar_version,
                    note,
                    java,
                } => {
                    if source == Source::Geyser {
                        i.facts.java = java;
                        i.facts.download_error = None;
                        i.geyser_version = Some(jar_version.clone());
                    }
                    push_log(
                        i,
                        n,
                        now,
                        source,
                        LogLevel::Info,
                        &format!("{name} {jar_version} ready to start"),
                    );
                    if let Some(note) = note {
                        push_log(i, n, now, source, LogLevel::Warn, &note);
                    }
                }
                SupervisorMsg::PrepareFailed(e) => {
                    match e.kind {
                        PrepErrorKind::NoJava => i.facts.java = JavaStatus::Missing,
                        PrepErrorKind::NoBroadcaster => i.facts.broadcaster_missing = true,
                        PrepErrorKind::JavaTooOld { major } => {
                            i.facts.java = JavaStatus::TooOld {
                                major,
                                minimum: companion::MIN_JAVA_MAJOR,
                            }
                        }
                        PrepErrorKind::Download => i.facts.download_error = Some(e.message.clone()),
                        PrepErrorKind::Io | PrepErrorKind::Config => {}
                    }
                    push_log(
                        i,
                        n,
                        now,
                        source,
                        LogLevel::Error,
                        &format!("{name}: {}", e.message),
                    );
                }
                SupervisorMsg::Spawned { pid } => {
                    set(i, CompanionState::Starting);
                    if source == Source::Xbox {
                        i.facts.broadcaster_missing = false;
                    } else {
                        i.facts.nethernet_failed = None;
                    }
                    let text = match pid {
                        Some(p) => format!("{name} started (pid {p})"),
                        None => format!("{name} started"),
                    };
                    push_log(i, n, now, source, LogLevel::Info, &text);
                }
                SupervisorMsg::Line(_) => {}
                SupervisorMsg::Exited { code } => {
                    push_log(
                        i,
                        n,
                        now,
                        source,
                        LogLevel::Warn,
                        &format!("{name} exited with code {code}"),
                    );
                    if source == Source::Geyser {
                        i.facts.geyser_ready = false;
                        i.restarts += 1;
                        for gone in std::mem::take(&mut i.players) {
                            n.push(Notice::Left(gone));
                        }
                    } else {
                        i.facts.xbox_session_since_ms = None;
                    }
                }
                SupervisorMsg::Retrying { attempt, wait_ms } => {
                    set(i, CompanionState::Backoff { attempt, wait_ms });
                    push_log(
                        i,
                        n,
                        now,
                        source,
                        LogLevel::Info,
                        &format!("{name} restarts in {wait_ms} ms (attempt {attempt})"),
                    );
                }
                SupervisorMsg::GaveUp(reason) => {
                    if !(source == Source::Xbox && i.facts.broadcaster_missing) {
                        i.facts.crash_loop = Some(reason.clone());
                    }
                    set(
                        i,
                        CompanionState::GaveUp {
                            reason: reason.clone(),
                        },
                    );
                    push_log(
                        i,
                        n,
                        now,
                        source,
                        LogLevel::Error,
                        &format!("{name}: {reason}"),
                    );
                }
                SupervisorMsg::Stopped => {
                    set(i, CompanionState::Stopped);
                    if source == Source::Geyser {
                        i.facts.geyser_ready = false;
                    }
                    push_log(
                        i,
                        n,
                        now,
                        source,
                        LogLevel::Info,
                        &format!("{name} stopped"),
                    );
                }
                SupervisorMsg::GateTimedOut => {
                    push_log(
                        i,
                        n,
                        now,
                        source,
                        LogLevel::Warn,
                        "Geyser was not ready in time, starting the Xbox broadcaster anyway",
                    );
                }
            }
        });
    }
}

fn push_log(
    i: &mut Inner,
    n: &mut Vec<Notice>,
    now: u64,
    source: Source,
    level: LogLevel,
    text: &str,
) {
    let entry = i.log.push(now, source, level, text);
    n.push(Notice::Log(entry));
}

impl MsgSink for Shared {
    fn msg(&self, source: Source, msg: SupervisorMsg) {
        self.handle_msg(source, msg);
    }
}

pub struct Bridge {
    shared: Arc<Shared>,
    runtime: Mutex<Runtime>,
}

#[derive(Default)]
struct Runtime {
    stops: Vec<Arc<AtomicBool>>,
    threads: Vec<JoinHandle<()>>,
}

impl Bridge {
    pub fn new(config: Config, host: Arc<dyn HostCallbacks>) -> Bridge {
        Bridge::with_services(config, host, BridgeServices::system())
    }

    pub fn with_services(
        config: Config,
        host: Arc<dyn HostCallbacks>,
        services: BridgeServices,
    ) -> Bridge {
        let inner = Inner {
            wanted: false,
            ever_started: false,
            state: SessionState::Off,
            geyser: CompanionState::Idle,
            xbox: CompanionState::Idle,
            log: ConnectionLog::new(config.log_capacity),
            players: Vec::new(),
            facts: Facts::for_start(config.assisted_joins),
            restarts: 0,
            started_at: None,
            geyser_version: None,
        };
        Bridge {
            shared: Arc::new(Shared {
                config,
                services,
                host,
                inner: Mutex::new(inner),
            }),
            runtime: Mutex::new(Runtime::default()),
        }
    }

    pub fn config(&self) -> &Config {
        &self.shared.config
    }

    pub fn start(&self) -> Result<(), BridgeError> {
        let cfg = &self.shared.config;
        if !cfg.enabled {
            return Err(BridgeError::Disabled);
        }
        cfg.validate().map_err(BridgeError::InvalidConfig)?;
        let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let already = self.shared.with_inner(|i, n, now| {
            if i.wanted {
                return true;
            }
            i.wanted = true;
            i.ever_started = true;
            i.geyser = CompanionState::Idle;
            i.xbox = CompanionState::Idle;
            i.facts = Facts::for_start(cfg.assisted_joins);
            i.players.clear();
            i.restarts = 0;
            i.started_at = Some(now);
            i.geyser_version = None;
            push_log(
                i,
                n,
                now,
                Source::Bridge,
                LogLevel::Info,
                "Bedrock bridge starting",
            );
            false
        });
        if already {
            return Ok(());
        }
        let svc = self.shared.services.clone();
        let policy = Policy {
            poll_ms: svc.poll_ms,
            ..Policy::from_config(cfg)
        };
        let sink: Arc<dyn MsgSink> = self.shared.clone();

        let geyser_stop = Arc::new(AtomicBool::new(false));
        let cfg_g = cfg.clone();
        let svc_g = svc.companion();
        let geyser = spawn_supervisor(Supervise {
            source: Source::Geyser,
            prepare: Box::new(move || companion::prepare_geyser(&cfg_g, &svc_g)),
            after_exit: None,
            gate: None,
            fatal_exits: &[],
            spawner: svc.spawner.clone(),
            sink: sink.clone(),
            stop: geyser_stop.clone(),
            policy,
        });
        runtime.stops.push(geyser_stop);
        runtime.threads.push(geyser);

        if cfg.xbox_enabled {
            let store = self.secret_store();
            let xbox_stop = Arc::new(AtomicBool::new(false));
            let cfg_x = cfg.clone();
            let svc_x = svc.companion();
            let store_prep = store.clone();
            let store_after = store;
            let dir = cfg.xbox_dir();
            let shared_after = self.shared.clone();
            let shared_gate = self.shared.clone();
            let xbox = spawn_supervisor(Supervise {
                source: Source::Xbox,
                prepare: Box::new(move || {
                    companion::prepare_xbox(&cfg_x, &svc_x, store_prep.as_deref())
                }),
                after_exit: Some(Box::new(move || {
                    if let Some(store) = &store_after
                        && let Err(e) = secret::seal_xbox_cache(&**store, &dir)
                    {
                        shared_after.log(
                            Source::Bridge,
                            LogLevel::Warn,
                            &format!("Could not seal the Xbox tokens: {e}"),
                        );
                    }
                })),
                gate: Some((
                    Box::new(move || lock(&shared_gate.inner).facts.geyser_ready),
                    XBOX_GATE_TIMEOUT_MS,
                )),
                fatal_exits: XBOX_FATAL_EXITS,
                spawner: svc.spawner.clone(),
                sink,
                stop: xbox_stop.clone(),
                policy,
            });
            runtime.stops.push(xbox_stop);
            runtime.threads.push(xbox);
        }
        Ok(())
    }

    fn secret_store(&self) -> Option<Arc<dyn SecretStore>> {
        let cfg = &self.shared.config;
        if !cfg.seal_xbox_cache {
            return None;
        }
        self.shared.services.secrets.clone().or_else(|| {
            match secret::default_store(&cfg.data_dir.join("secrets")) {
                Ok(s) => Some(Arc::from(s)),
                Err(e) => {
                    self.shared.log(
                        Source::Bridge,
                        LogLevel::Warn,
                        &format!("Xbox tokens stay unsealed: {e}"),
                    );
                    None
                }
            }
        })
    }

    pub fn xbox_sign_in(&self) -> Result<(), SignInError> {
        let cfg = &self.shared.config;
        if !cfg.enabled || !cfg.xbox_enabled {
            return Err(SignInError::Disabled);
        }
        if lock(&self.shared.inner).wanted {
            return Err(SignInError::Busy);
        }
        cfg.validate()
            .map_err(|i| SignInError::Prepare(format!("{}: {}", i[0].field, i[0].message)))?;
        let store = self.secret_store();
        let prepared =
            companion::prepare_xbox_setup(cfg, &self.shared.services.companion(), store.as_deref())
                .map_err(|e| SignInError::Prepare(e.message))?;
        let mut handle = self
            .shared
            .services
            .spawner
            .spawn(&prepared.spec)
            .map_err(|e| SignInError::Spawn(e.to_string()))?;
        let lines = handle.take_lines();
        let poll = std::time::Duration::from_millis(self.shared.services.poll_ms.max(1));
        let end =
            std::time::Instant::now() + std::time::Duration::from_millis(XBOX_SETUP_TIMEOUT_MS);
        let code = loop {
            if let Ok(l) = lines.recv_timeout(poll) {
                self.shared.handle_line(Source::Xbox, &l);
            }
            match handle.try_wait() {
                Ok(Some(code)) => break Some(code),
                Ok(None) if std::time::Instant::now() < end => {}
                _ => {
                    handle.kill();
                    break None;
                }
            }
        };
        while let Ok(l) = lines.try_recv() {
            self.shared.handle_line(Source::Xbox, &l);
        }
        if let Some(store) = &store
            && let Err(e) = secret::seal_xbox_cache(&**store, &prepared.spec.cwd)
        {
            self.shared.log(
                Source::Bridge,
                LogLevel::Warn,
                &format!("Could not seal the Xbox tokens: {e}"),
            );
        }
        match code {
            Some(0) => Ok(()),
            Some(code) => Err(SignInError::Failed { code }),
            None => Err(SignInError::TimedOut),
        }
    }

    pub fn stop(&self) {
        let (stops, threads) = {
            let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            (
                std::mem::take(&mut runtime.stops),
                std::mem::take(&mut runtime.threads),
            )
        };
        if stops.is_empty() && threads.is_empty() {
            return;
        }
        self.shared.with_inner(|i, n, now| {
            i.wanted = false;
            push_log(
                i,
                n,
                now,
                Source::Bridge,
                LogLevel::Info,
                "Bedrock bridge stopping",
            );
        });
        for s in &stops {
            s.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        for t in threads {
            let _ = t.join();
        }
        self.shared.with_inner(|i, n, now| {
            i.geyser = CompanionState::Stopped;
            if self.shared.config.xbox_enabled {
                i.xbox = CompanionState::Stopped;
            }
            i.facts.geyser_ready = false;
            for gone in std::mem::take(&mut i.players) {
                n.push(Notice::Left(gone));
            }
            push_log(
                i,
                n,
                now,
                Source::Bridge,
                LogLevel::Info,
                "Bedrock bridge stopped",
            );
        });
    }

    pub fn status(&self) -> Status {
        let i = lock(&self.shared.inner);
        Status {
            state: i.state.clone(),
            geyser: i.geyser.clone(),
            xbox: i.xbox.clone(),
            players: i.players.len() as u32,
            bedrock_port: self.shared.config.bedrock_port,
            xbox_gamertag: i.facts.xbox_gamertag.clone(),
            xbox_session_active: i.facts.xbox_session_since_ms.is_some(),
            xbox_sign_in: match &i.facts.xbox_auth {
                XboxAuth::SignInRequired { url, code } | XboxAuth::Expired { url, code }
                    if !url.is_empty() =>
                {
                    Some(SignInPrompt {
                        url: url.clone(),
                        code: code.clone(),
                    })
                }
                _ => None,
            },
            geyser_version: i.geyser_version.clone(),
            xbox_bedrock_version: i.facts.xbox_bedrock_version.clone(),
            restarts: i.restarts,
            started_at_ms: i.started_at,
        }
    }

    pub fn log(&self, last: usize) -> Vec<LogEntry> {
        lock(&self.shared.inner).log.tail(last)
    }

    pub fn log_since(&self, ts_ms: u64) -> Vec<LogEntry> {
        lock(&self.shared.inner).log.since(ts_ms)
    }

    pub fn diagnose(&self) -> Vec<Diagnosis> {
        let now = self.shared.services.clock.now_ms();
        let i = lock(&self.shared.inner);
        if !i.wanted && !i.ever_started {
            return Vec::new();
        }
        diagnose(&i.facts, now)
    }

    pub fn players(&self) -> Vec<Player> {
        lock(&self.shared.inner).players.clone()
    }

    pub fn set_player_ping(&self, java_name: &str, ms: u32) -> bool {
        self.shared.with_inner(|i, _, _| {
            match i.players.iter_mut().find(|p| p.java_name == java_name) {
                Some(p) => {
                    p.ping_ms = Some(ms);
                    true
                }
                None => false,
            }
        })
    }

    pub fn ping_of(&self, java_name: &str) -> Option<u32> {
        lock(&self.shared.inner)
            .players
            .iter()
            .find(|p| p.java_name == java_name)
            .and_then(|p| p.ping_ms)
    }

    pub fn register_floodgate_player(&self, data: &BedrockData) -> Result<Player, IdentityError> {
        let uuid = identity::xuid_to_uuid(&data.xuid)?;
        let java_name = identity::java_username(&data.username, &self.shared.config.name_prefix)?;
        Ok(self.shared.with_inner(|i, n, now| {
            let mut notice = None;
            let pos = i.players.iter().position(|p| p.java_name == java_name);
            let idx = match pos {
                Some(p) => p,
                None => {
                    i.players.push(Player {
                        bedrock_name: data.username.clone(),
                        java_name: java_name.clone(),
                        xuid: None,
                        uuid: None,
                        device_os: None,
                        language: None,
                        ping_ms: None,
                        joined_at_ms: now,
                    });
                    notice = Some(i.players.len() - 1);
                    i.players.len() - 1
                }
            };
            let p = &mut i.players[idx];
            p.xuid = Some(data.xuid.clone());
            p.uuid = Some(uuid);
            p.device_os = Some(data.device_os);
            p.language = Some(data.language_code.clone());
            let out = p.clone();
            if notice.is_some() {
                n.push(Notice::Joined(out.clone()));
            }
            out
        }))
    }

    pub fn report_relay_unreachable(&self, unreachable: bool) {
        self.shared.with_inner(|i, n, now| {
            if i.facts.relay_unreachable != unreachable {
                i.facts.relay_unreachable = unreachable;
                let text = if unreachable {
                    "The relay for Java friends is unreachable"
                } else {
                    "The relay for Java friends is reachable again"
                };
                push_log(i, n, now, Source::Bridge, LogLevel::Info, text);
            }
        });
    }

    pub fn floodgate_key(&self) -> Result<FloodgateKey, companion::PrepError> {
        companion::ensure_floodgate_key(&self.shared.config.floodgate_key_path())
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
