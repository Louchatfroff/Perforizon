use crate::config::{AuthMode, Config};
use crate::diagnose::JavaStatus;
use crate::events::Source;
use crate::floodgate::{FloodgateKey, KEY_LEN};
use crate::secret;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const MIN_JAVA_MAJOR: u32 = 21;
pub const GEYSER_STOP_COMMAND: &str = "geyser stop";
pub const GEYSER_JAR_PREFIX: &str = "geyser-standalone-";

pub fn geyser_build_url(versions: &str) -> String {
    format!("{versions}/latest/builds/latest")
}

pub fn geyser_download_url(versions: &str, version: &str, build: u64) -> String {
    format!("{versions}/{version}/builds/{build}/downloads/standalone")
}

pub trait Env: Send + Sync {
    fn var(&self, name: &str) -> Option<String>;
    fn is_file(&self, path: &Path) -> bool;
    fn exe_dir(&self) -> Option<PathBuf> {
        None
    }
}

pub struct SystemEnv;

impl Env for SystemEnv {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn exe_dir(&self) -> Option<PathBuf> {
        std::env::current_exe()
            .ok()?
            .parent()
            .map(Path::to_path_buf)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub stop_command: Option<String>,
    pub low_priority: bool,
}

pub trait ProcessHandle: Send {
    fn take_lines(&mut self) -> Receiver<String>;
    fn try_wait(&mut self) -> io::Result<Option<i32>>;
    fn request_stop(&mut self);
    fn kill(&mut self);
    fn id(&self) -> Option<u32>;
}

pub trait Spawner: Send + Sync {
    fn spawn(&self, spec: &ProcessSpec) -> io::Result<Box<dyn ProcessHandle>>;
    fn capture(&self, program: &Path, args: &[&str]) -> io::Result<String>;
}

pub trait Downloader: Send + Sync {
    fn get_text(&self, url: &str) -> Result<String, String>;
    fn download(&self, url: &str, dest: &Path) -> Result<(), String>;
}

#[cfg(windows)]
fn hide_and_lower(cmd: &mut std::process::Command, low_priority: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    let mut flags = CREATE_NO_WINDOW;
    if low_priority {
        flags |= BELOW_NORMAL_PRIORITY_CLASS;
    }
    cmd.creation_flags(flags);
}

#[cfg(not(windows))]
fn hide_and_lower(_cmd: &mut std::process::Command, _low_priority: bool) {}

pub struct OsSpawner;

struct OsHandle {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    lines: Option<Receiver<String>>,
    stop_command: Option<String>,
}

fn pump<R: Read + Send + 'static>(mut reader: R, tx: mpsc::Sender<String>) {
    std::thread::spawn(move || {
        let mut pending: Vec<u8> = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    while let Some(pos) = pending.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = pending.drain(..=pos).collect();
                        let text = String::from_utf8_lossy(&line).trim_end().to_string();
                        if tx.send(text).is_err() {
                            return;
                        }
                    }
                    if pending.len() > 64 * 1024 {
                        pending.clear();
                    }
                }
            }
        }
        if !pending.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&pending).trim_end().to_string());
        }
    });
}

impl ProcessHandle for OsHandle {
    fn take_lines(&mut self) -> Receiver<String> {
        self.lines.take().unwrap_or_else(|| mpsc::channel().1)
    }

    fn try_wait(&mut self) -> io::Result<Option<i32>> {
        Ok(self.child.try_wait()?.map(|s| s.code().unwrap_or(-1)))
    }

    fn request_stop(&mut self) {
        use std::io::Write;
        match (self.stdin.as_mut(), self.stop_command.as_ref()) {
            (Some(stdin), Some(cmd)) => {
                let _ = writeln!(stdin, "{cmd}");
                let _ = stdin.flush();
            }
            (_, None) => drop(self.stdin.take()),
            _ => {}
        }
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn id(&self) -> Option<u32> {
        Some(self.child.id())
    }
}

impl Spawner for OsSpawner {
    fn spawn(&self, spec: &ProcessSpec) -> io::Result<Box<dyn ProcessHandle>> {
        use std::process::{Command, Stdio};
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_and_lower(&mut cmd, spec.low_priority);
        let mut child = cmd.spawn()?;
        crate::job::adopt(&child);
        let (tx, rx) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            pump(out, tx.clone());
        }
        if let Some(err) = child.stderr.take() {
            pump(err, tx);
        }
        let stdin = child.stdin.take();
        Ok(Box::new(OsHandle {
            child,
            stdin,
            lines: Some(rx),
            stop_command: spec.stop_command.clone(),
        }))
    }

    fn capture(&self, program: &Path, args: &[&str]) -> io::Result<String> {
        use std::process::Command;
        let mut cmd = Command::new(program);
        cmd.args(args);
        hide_and_lower(&mut cmd, false);
        let out = cmd.output()?;
        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok(text)
    }
}

pub struct CurlDownloader;

impl Downloader for CurlDownloader {
    fn get_text(&self, url: &str) -> Result<String, String> {
        let mut cmd = std::process::Command::new("curl");
        cmd.args(["-fsSL", "--max-time", "60", "-A", "horizon-bedrock", url]);
        hide_and_lower(&mut cmd, false);
        let out = cmd.output().map_err(|e| format!("cannot run curl: {e}"))?;
        if !out.status.success() {
            return Err(format!("{url}: curl exited with {}", out.status));
        }
        String::from_utf8(out.stdout).map_err(|_| format!("{url}: response is not UTF-8"))
    }

    fn download(&self, url: &str, dest: &Path) -> Result<(), String> {
        let mut cmd = std::process::Command::new("curl");
        cmd.args(["-fsSL", "--max-time", "900", "-A", "horizon-bedrock", "-o"])
            .arg(dest)
            .arg(url);
        hide_and_lower(&mut cmd, false);
        let status = cmd.status().map_err(|e| format!("cannot run curl: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{url}: curl exited with {status}"))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepErrorKind {
    NoJava,
    NoBroadcaster,
    JavaTooOld { major: u32 },
    Download,
    Io,
    Config,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrepError {
    pub kind: PrepErrorKind,
    pub message: String,
}

impl PrepError {
    fn new(kind: PrepErrorKind, message: impl Into<String>) -> Self {
        PrepError {
            kind,
            message: message.into(),
        }
    }

    pub fn retryable(&self) -> bool {
        matches!(self.kind, PrepErrorKind::Download | PrepErrorKind::Io)
    }
}

impl std::fmt::Display for PrepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PrepError {}

pub fn java_exe_name() -> &'static str {
    if cfg!(windows) { "java.exe" } else { "java" }
}

pub fn find_java(configured: Option<&Path>, env: &dyn Env) -> Option<PathBuf> {
    if let Some(p) = configured {
        return env.is_file(p).then(|| p.to_path_buf());
    }
    if let Some(home) = env.var("JAVA_HOME").filter(|h| !h.is_empty()) {
        let candidate = Path::new(&home).join("bin").join(java_exe_name());
        if env.is_file(&candidate) {
            return Some(candidate);
        }
    }
    let path = env.var("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(java_exe_name()))
        .find(|c| env.is_file(c))
}

pub fn parse_java_major(output: &str) -> Option<u32> {
    let rest = output.split("version \"").nth(1)?;
    let ver = rest.split('"').next()?;
    let mut parts = ver.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

pub fn probe_java(
    spawner: &dyn Spawner,
    env: &dyn Env,
    configured: Option<&Path>,
) -> Result<(PathBuf, JavaStatus), PrepError> {
    let Some(java) = find_java(configured, env) else {
        return Err(PrepError::new(
            PrepErrorKind::NoJava,
            "no Java runtime found (configured path, JAVA_HOME, PATH)",
        ));
    };
    let out = spawner.capture(&java, &["-version"]).map_err(|e| {
        PrepError::new(
            PrepErrorKind::Io,
            format!("cannot run {}: {e}", java.display()),
        )
    })?;
    let Some(major) = parse_java_major(&out) else {
        return Err(PrepError::new(
            PrepErrorKind::Io,
            format!("cannot read the Java version from {}", java.display()),
        ));
    };
    if major < MIN_JAVA_MAJOR {
        return Err(PrepError::new(
            PrepErrorKind::JavaTooOld { major },
            format!("Java {major} found, {MIN_JAVA_MAJOR} or newer needed"),
        ));
    }
    Ok((java, JavaStatus::Found { major }))
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JarInfo {
    pub path: PathBuf,
    pub version: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeyserBuild {
    pub version: String,
    pub build: u64,
    pub sha256: String,
}

pub fn parse_geyser_build(json: &str) -> Result<GeyserBuild, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("bad build metadata: {e}"))?;
    let version = v["version"]
        .as_str()
        .ok_or("build metadata has no version")?;
    let build = v["build"]
        .as_u64()
        .ok_or("build metadata has no build number")?;
    let sha = v["downloads"]["standalone"]["sha256"]
        .as_str()
        .ok_or("build metadata has no standalone sha256")?;
    Ok(GeyserBuild {
        version: version.to_string(),
        build,
        sha256: sha.to_lowercase(),
    })
}

fn fetch_verified(
    dl: &dyn Downloader,
    url: &str,
    dest: &Path,
    expected: Option<&str>,
) -> Result<(), PrepError> {
    if dest.is_file() {
        match (expected, sha256_file(dest)) {
            (Some(want), Ok(got)) if got == want => return Ok(()),
            (None, Ok(_)) => return Ok(()),
            _ => {}
        }
    }
    let part = dest.with_extension("part");
    let _ = std::fs::remove_file(&part);
    dl.download(url, &part)
        .map_err(|e| PrepError::new(PrepErrorKind::Download, e))?;
    let got = sha256_file(&part).map_err(|e| PrepError::new(PrepErrorKind::Io, e.to_string()))?;
    if let Some(want) = expected
        && got != want
    {
        let _ = std::fs::remove_file(&part);
        return Err(PrepError::new(
            PrepErrorKind::Download,
            format!("checksum mismatch for {url}: expected {want}, got {got}"),
        ));
    }
    std::fs::rename(&part, dest).map_err(|e| PrepError::new(PrepErrorKind::Io, e.to_string()))
}

fn trailing_number(name: &str) -> u64 {
    name.trim_end_matches(".jar")
        .rsplit('-')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

pub fn newest_cached(cache: &Path, prefix: &str) -> Option<PathBuf> {
    let mut found: Vec<(u64, PathBuf)> = std::fs::read_dir(cache)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            (name.starts_with(prefix) && name.ends_with(".jar"))
                .then(|| (trailing_number(&name), e.path()))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, p)| p)
}

fn offline_fallback(cache: &Path, prefix: &str, why: PrepError) -> Result<JarInfo, PrepError> {
    match newest_cached(cache, prefix) {
        Some(path) => Ok(JarInfo {
            version: path
                .file_stem()
                .map(|s| s.to_string_lossy().trim_start_matches(prefix).to_string())
                .unwrap_or_default(),
            note: Some(format!("using the cached jar because: {}", why.message)),
            path,
        }),
        None => Err(why),
    }
}

pub fn ensure_geyser_jar(dl: &dyn Downloader, cache: &Path) -> Result<JarInfo, PrepError> {
    std::fs::create_dir_all(cache).map_err(|e| PrepError::new(PrepErrorKind::Io, e.to_string()))?;
    let Some(addresses) = crate::addresses() else {
        let why = "this build has no Geyser download address".to_string();
        return offline_fallback(
            cache,
            GEYSER_JAR_PREFIX,
            PrepError::new(PrepErrorKind::Download, why),
        );
    };
    let versions = addresses.geyser_versions;
    let meta = dl
        .get_text(&geyser_build_url(versions))
        .map_err(|e| PrepError::new(PrepErrorKind::Download, e))
        .and_then(|t| {
            parse_geyser_build(&t).map_err(|e| PrepError::new(PrepErrorKind::Download, e))
        });
    let build = match meta {
        Ok(b) => b,
        Err(e) => return offline_fallback(cache, GEYSER_JAR_PREFIX, e),
    };
    let dest = cache.join(format!(
        "{GEYSER_JAR_PREFIX}{}-{}.jar",
        build.version, build.build
    ));
    let url = geyser_download_url(versions, &build.version, build.build);
    match fetch_verified(dl, &url, &dest, Some(&build.sha256)) {
        Ok(()) => Ok(JarInfo {
            path: dest,
            version: format!("{}-{}", build.version, build.build),
            note: None,
        }),
        Err(e) => offline_fallback(cache, GEYSER_JAR_PREFIX, e),
    }
}

pub fn ensure_floodgate_key(path: &Path) -> Result<FloodgateKey, PrepError> {
    if let Ok(key) = FloodgateKey::from_file(path) {
        return Ok(key);
    }
    let mut bytes = [0u8; KEY_LEN];
    getrandom::fill(&mut bytes)
        .map_err(|e| PrepError::new(PrepErrorKind::Io, format!("no randomness: {e}")))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| PrepError::new(PrepErrorKind::Io, e.to_string()))?;
    }
    std::fs::write(path, bytes).map_err(|e| PrepError::new(PrepErrorKind::Io, e.to_string()))?;
    secret::restrict_to_current_user(path);
    FloodgateKey::from_bytes(&bytes).map_err(|e| PrepError::new(PrepErrorKind::Io, e.to_string()))
}

#[derive(Debug, Clone)]
pub struct Prepared {
    pub spec: ProcessSpec,
    pub java: JavaStatus,
    pub jar_version: String,
    pub note: Option<String>,
}

fn jvm_args(memory_mb: u32, jar: &Path) -> Vec<String> {
    vec![
        format!("-Xmx{memory_mb}M"),
        "-XX:+UseSerialGC".into(),
        "-Dfile.encoding=UTF-8".into(),
        "-jar".into(),
        jar.to_string_lossy().to_string(),
    ]
}

fn io_err(e: io::Error) -> PrepError {
    PrepError::new(PrepErrorKind::Io, e.to_string())
}

pub struct Services {
    pub spawner: Arc<dyn Spawner>,
    pub downloader: Arc<dyn Downloader>,
    pub env: Arc<dyn Env>,
}

pub fn prepare_geyser(cfg: &Config, svc: &Services) -> Result<Prepared, PrepError> {
    cfg.validate().map_err(|issues| {
        PrepError::new(
            PrepErrorKind::Config,
            issues
                .iter()
                .map(|i| format!("{}: {}", i.field, i.message))
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;
    let (java, status) = probe_java(&*svc.spawner, &*svc.env, cfg.java_path.as_deref())?;
    let jar = match &cfg.geyser_jar {
        Some(p) if p.is_file() => JarInfo {
            path: p.clone(),
            version: "custom".into(),
            note: None,
        },
        Some(p) => {
            return Err(PrepError::new(
                PrepErrorKind::Config,
                format!("geyser_jar {} does not exist", p.display()),
            ));
        }
        None => ensure_geyser_jar(&*svc.downloader, &cfg.jar_cache_dir())?,
    };
    let dir = cfg.geyser_dir();
    std::fs::create_dir_all(&dir).map_err(io_err)?;
    if cfg.auth == AuthMode::Floodgate {
        ensure_floodgate_key(&cfg.floodgate_key_path())?;
    }
    std::fs::write(dir.join("config.yml"), cfg.geyser_config_yaml()).map_err(io_err)?;
    let mut args = jvm_args(cfg.jvm_max_memory_mb, &absolute(jar.path.clone()));
    args.extend(["--nogui".into(), "-c".into(), "config.yml".into()]);
    Ok(Prepared {
        spec: ProcessSpec {
            program: java,
            args,
            cwd: dir,
            stop_command: Some(GEYSER_STOP_COMMAND.into()),
            low_priority: true,
        },
        java: status,
        jar_version: jar.version,
        note: jar.note,
    })
}

fn absolute(p: PathBuf) -> PathBuf {
    std::path::absolute(&p).unwrap_or(p)
}

pub fn xbox_exe_name() -> String {
    format!(
        "{}{}",
        crate::config::XBOX_EXE_STEM,
        std::env::consts::EXE_SUFFIX
    )
}

pub fn find_xbox_exe(cfg: &Config, env: &dyn Env) -> Result<PathBuf, PrepError> {
    if let Some(p) = &cfg.xbox_exe {
        return if env.is_file(p) {
            Ok(p.clone())
        } else {
            Err(PrepError::new(
                PrepErrorKind::Config,
                format!("xbox_exe {} does not exist", p.display()),
            ))
        };
    }
    let name = xbox_exe_name();
    env.exe_dir()
        .map(|d| d.join(&name))
        .into_iter()
        .chain([cfg.data_dir.join(&name)])
        .find(|c| env.is_file(c))
        .ok_or_else(|| {
            PrepError::new(
                PrepErrorKind::NoBroadcaster,
                format!(
                    "{name} not found next to the game or in {}: it is a separate GPL program you install yourself",
                    cfg.data_dir.display()
                ),
            )
        })
}

fn prepare_xbox_with(
    cfg: &Config,
    svc: &Services,
    store: Option<&dyn secret::SecretStore>,
    mode_args: &[&str],
) -> Result<Prepared, PrepError> {
    let exe = absolute(find_xbox_exe(cfg, &*svc.env)?);
    let dir = absolute(cfg.xbox_dir());
    std::fs::create_dir_all(&dir).map_err(io_err)?;
    let config = dir.join(crate::config::XBOX_CONFIG_FILE);
    std::fs::write(&config, cfg.xbox_config_toml()).map_err(io_err)?;
    if let Some(store) = store {
        secret::unseal_xbox_cache(store, &dir)
            .map_err(|e| PrepError::new(PrepErrorKind::Io, e.to_string()))?;
    }
    let mut args = vec![
        "--config".to_string(),
        config.to_string_lossy().to_string(),
        "--data-dir".to_string(),
        dir.to_string_lossy().to_string(),
    ];
    args.extend(mode_args.iter().map(|s| s.to_string()));
    Ok(Prepared {
        jar_version: exe
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        spec: ProcessSpec {
            program: exe,
            args,
            cwd: dir,
            stop_command: None,
            low_priority: true,
        },
        java: JavaStatus::Unknown,
        note: None,
    })
}

pub fn prepare_xbox(
    cfg: &Config,
    svc: &Services,
    store: Option<&dyn secret::SecretStore>,
) -> Result<Prepared, PrepError> {
    prepare_xbox_with(cfg, svc, store, &[])
}

pub fn prepare_xbox_setup(
    cfg: &Config,
    svc: &Services,
    store: Option<&dyn secret::SecretStore>,
) -> Result<Prepared, PrepError> {
    prepare_xbox_with(cfg, svc, store, &["--setup"])
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub max_restarts: u32,
    pub initial_backoff_ms: u64,
    pub max_backoff_ms: u64,
    pub stable_after_ms: u64,
    pub stop_timeout_ms: u64,
    pub poll_ms: u64,
}

impl Policy {
    pub fn from_config(c: &Config) -> Policy {
        Policy {
            max_restarts: c.max_restarts,
            initial_backoff_ms: c.backoff_initial_ms,
            max_backoff_ms: c.backoff_max_ms,
            stable_after_ms: c.stable_after_ms,
            stop_timeout_ms: c.stop_timeout_ms,
            poll_ms: 100,
        }
    }

    pub fn backoff(&self, attempt: u32) -> u64 {
        let shift = attempt.saturating_sub(1).min(32);
        self.initial_backoff_ms
            .saturating_mul(1u64 << shift)
            .min(self.max_backoff_ms)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupervisorMsg {
    Preparing,
    Prepared {
        jar_version: String,
        note: Option<String>,
        java: JavaStatus,
    },
    PrepareFailed(PrepError),
    Spawned {
        pid: Option<u32>,
    },
    Line(String),
    Exited {
        code: i32,
    },
    Retrying {
        attempt: u32,
        wait_ms: u64,
    },
    GaveUp(String),
    Stopped,
    GateTimedOut,
}

pub trait MsgSink: Send + Sync {
    fn msg(&self, source: Source, msg: SupervisorMsg);
}

pub type PrepareFn = Box<dyn Fn() -> Result<Prepared, PrepError> + Send + Sync>;
pub type HookFn = Box<dyn Fn() + Send + Sync>;
pub type GateFn = Box<dyn Fn() -> bool + Send + Sync>;

pub struct Supervise {
    pub source: Source,
    pub prepare: PrepareFn,
    pub after_exit: Option<HookFn>,
    pub gate: Option<(GateFn, u64)>,
    pub fatal_exits: &'static [(i32, &'static str)],
    pub spawner: Arc<dyn Spawner>,
    pub sink: Arc<dyn MsgSink>,
    pub stop: Arc<AtomicBool>,
    pub policy: Policy,
}

fn sleep_unless_stopped(stop: &AtomicBool, ms: u64, step: u64) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        if stop.load(Ordering::SeqCst) {
            return true;
        }
        let left = end.saturating_duration_since(Instant::now());
        std::thread::sleep(left.min(Duration::from_millis(step.max(1))));
    }
    stop.load(Ordering::SeqCst)
}

enum RunEnd {
    Stopped,
    Exited(i32, Duration),
}

fn run_process(a: &Supervise, mut handle: Box<dyn ProcessHandle>) -> RunEnd {
    let lines = handle.take_lines();
    let started = Instant::now();
    let poll = Duration::from_millis(a.policy.poll_ms.max(1));
    let drain = || {
        while let Ok(l) = lines.try_recv() {
            a.sink.msg(a.source, SupervisorMsg::Line(l));
        }
    };
    loop {
        match lines.recv_timeout(poll) {
            Ok(l) => a.sink.msg(a.source, SupervisorMsg::Line(l)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(poll.min(Duration::from_millis(50)))
            }
        }
        if a.stop.load(Ordering::SeqCst) {
            handle.request_stop();
            let end = Instant::now() + Duration::from_millis(a.policy.stop_timeout_ms);
            let mut exited = false;
            while Instant::now() < end {
                drain();
                if matches!(handle.try_wait(), Ok(Some(_))) {
                    exited = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(a.policy.poll_ms.clamp(1, 50)));
            }
            if !exited {
                handle.kill();
            }
            drain();
            return RunEnd::Stopped;
        }
        match handle.try_wait() {
            Ok(Some(code)) => {
                drain();
                return RunEnd::Exited(code, started.elapsed());
            }
            Ok(None) => {}
            Err(_) => {
                handle.kill();
                drain();
                return RunEnd::Exited(-1, started.elapsed());
            }
        }
    }
}

fn supervise(a: Supervise) {
    let step = a.policy.poll_ms.min(50);
    if let Some((gate, timeout_ms)) = &a.gate {
        let end = Instant::now() + Duration::from_millis(*timeout_ms);
        while !gate() {
            if a.stop.load(Ordering::SeqCst) {
                a.sink.msg(a.source, SupervisorMsg::Stopped);
                return;
            }
            if Instant::now() >= end {
                a.sink.msg(a.source, SupervisorMsg::GateTimedOut);
                break;
            }
            std::thread::sleep(Duration::from_millis(step.max(1)));
        }
    }
    let mut attempt = 0u32;
    loop {
        if a.stop.load(Ordering::SeqCst) {
            a.sink.msg(a.source, SupervisorMsg::Stopped);
            return;
        }
        a.sink.msg(a.source, SupervisorMsg::Preparing);
        let last_reason: String;
        match (a.prepare)() {
            Err(e) => {
                let give_up = !e.retryable() || attempt >= a.policy.max_restarts;
                last_reason = e.message.clone();
                a.sink.msg(a.source, SupervisorMsg::PrepareFailed(e));
                if give_up {
                    a.sink.msg(a.source, SupervisorMsg::GaveUp(last_reason));
                    return;
                }
            }
            Ok(prepared) => {
                a.sink.msg(
                    a.source,
                    SupervisorMsg::Prepared {
                        jar_version: prepared.jar_version.clone(),
                        note: prepared.note.clone(),
                        java: prepared.java.clone(),
                    },
                );
                match a.spawner.spawn(&prepared.spec) {
                    Err(e) => {
                        last_reason =
                            format!("cannot start {}: {e}", prepared.spec.program.display());
                        a.sink.msg(
                            a.source,
                            SupervisorMsg::PrepareFailed(PrepError::new(
                                PrepErrorKind::Io,
                                &last_reason,
                            )),
                        );
                    }
                    Ok(handle) => {
                        a.sink
                            .msg(a.source, SupervisorMsg::Spawned { pid: handle.id() });
                        let end = run_process(&a, handle);
                        if let Some(hook) = &a.after_exit {
                            hook();
                        }
                        match end {
                            RunEnd::Stopped => {
                                a.sink.msg(a.source, SupervisorMsg::Stopped);
                                return;
                            }
                            RunEnd::Exited(code, ran) => {
                                if ran >= Duration::from_millis(a.policy.stable_after_ms) {
                                    attempt = 0;
                                }
                                last_reason = format!("the process exited with code {code}");
                                a.sink.msg(a.source, SupervisorMsg::Exited { code });
                                if let Some((_, why)) =
                                    a.fatal_exits.iter().find(|(c, _)| *c == code)
                                {
                                    a.sink.msg(
                                        a.source,
                                        SupervisorMsg::GaveUp(format!(
                                            "the process exited with code {code}: {why}"
                                        )),
                                    );
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
        attempt += 1;
        if attempt > a.policy.max_restarts {
            a.sink.msg(
                a.source,
                SupervisorMsg::GaveUp(format!(
                    "gave up after {} restarts: {last_reason}",
                    a.policy.max_restarts
                )),
            );
            return;
        }
        let wait = a.policy.backoff(attempt);
        a.sink.msg(
            a.source,
            SupervisorMsg::Retrying {
                attempt,
                wait_ms: wait,
            },
        );
        if sleep_unless_stopped(&a.stop, wait, step) {
            a.sink.msg(a.source, SupervisorMsg::Stopped);
            return;
        }
    }
}

pub fn spawn_supervisor(a: Supervise) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name(format!("bedrock-{:?}", a.source).to_lowercase())
        .spawn(move || supervise(a))
        .unwrap_or_else(|_| std::thread::spawn(|| {}))
}

#[cfg(test)]
#[path = "companion_tests.rs"]
mod tests;
