// Copyright (C) rtm516 and other MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! The service: sign-in, publish, keep-alive loop, reconnect with backoff, shutdown.
//! Part of perforizon-xbox-broadcast, GPL-3.0-only.
//!
//! Everything external comes in through `Deps`, so tests drive the whole thing with fakes.

use crate::auth::{AuthError, AuthManager};
use crate::config::Config;
use crate::friends::{FriendEvent, FriendManager};
use crate::http::{Http, Request};
use crate::nethernet::Pong;
use crate::raknet::{Pinger, ServerInfo};
use crate::relay::{self, RelayHandle, RelayParams, TargetCfg};
use crate::rta::{RtaConnector, RtaEvent};
use crate::session::{SessionError, SessionInfo, SessionManager};
use crate::signaling::TransportConnector;
use crate::store::{PlayerHistory, SecretStore};
use crate::util::{Backoff, Clock, Log, Shutdown};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub mod exit {
    pub const OK: i32 = 0;
    pub const INTERNAL: i32 = 1;
    pub const CONFIG: i32 = 2;
    /// Not signed in and the device-code sign-in did not complete (expired, declined, interrupted).
    pub const SIGN_IN: i32 = 3;
    /// The account itself cannot be used (age verification, no Xbox profile, region, child account).
    pub const ACCOUNT: i32 = 4;
    /// `--once` could not publish the session.
    pub const PUBLISH: i32 = 5;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Publish and keep the session alive until stopped.
    Run,
    /// Device-code sign-in only.
    Setup,
    /// Report sign-in and target state, then exit.
    Status,
    /// Publish one session, then exit.
    Once,
    /// Try request variants against session/start and report status codes only.
    Probe,
}

pub struct Deps {
    pub http: Arc<dyn Http>,
    pub clock: Arc<dyn Clock>,
    pub store: Arc<dyn SecretStore>,
    pub rta: Arc<dyn RtaConnector>,
    pub signaling: Arc<dyn TransportConnector>,
    pub pinger: Arc<dyn Pinger>,
    pub log: Arc<Log>,
    pub shutdown: Arc<Shutdown>,
    pub history: PlayerHistory,
    /// The running join relay (None before the first publish and in `--once`).
    pub relay: Option<RelayHandle>,
    /// How long the main loop blocks on events before checking timers (1 s in production).
    pub tick: Duration,
}

fn account_fatal(e: &AuthError) -> bool {
    matches!(e, AuthError::AgeVerification | AuthError::Xbl { .. })
}

fn exit_for(e: &AuthError) -> i32 {
    match e {
        AuthError::SignInRequired | AuthError::Denied(_) | AuthError::Expired => exit::SIGN_IN,
        e if account_fatal(e) => exit::ACCOUNT,
        _ => exit::INTERNAL,
    }
}

/// Bedrock version and protocol that are advertised and sent to Minecraft services.
#[derive(Debug, Clone, PartialEq)]
pub struct Versions {
    pub version: String,
    pub protocol: u32,
}

pub fn target_cfg(cfg: &Config) -> TargetCfg {
    TargetCfg {
        host: cfg.target.host.clone(),
        port: cfg.target.port,
        https: cfg.target.https,
    }
}

/// The `GET /v1/join` status as the RakNet-style info the rest of the code works with.
fn pong_info(p: &Pong) -> ServerInfo {
    ServerInfo {
        motd: p.name.clone(),
        protocol: p.protocol,
        version: p.version.clone(),
        players: p.players,
        max_players: p.max_players,
        level_name: p.level.clone(),
        game_mode: match p.game_type {
            0 => "Survival",
            1 => "Creative",
            2 => "Adventure",
            _ => "",
        }
        .into(),
    }
}

const KNOWN_PROTOCOL_VERSIONS: &[(u32, &str)] = &[(2225, "26.60")];

const ACCEPTED_AUTH_VERSION: &str = "1.21.100";

pub fn game_version_candidates(cfg: &Config, v: &Versions) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    if let Some(x) = &cfg.session.auth_game_version {
        push(x.clone());
    }
    push(ACCEPTED_AUTH_VERSION.to_string());
    if let Some((_, known)) = KNOWN_PROTOCOL_VERSIONS
        .iter()
        .find(|(p, _)| *p == v.protocol)
    {
        push((*known).to_string());
    }
    push(v.version.clone());
    if let Some((major, minor)) = v.version.split_once('.') {
        if minor.len() == 2 && minor.chars().all(|c| c.is_ascii_digit()) {
            push(format!("{major}.{}0", &minor[..1]));
        }
    }
    out
}

/// Which version to advertise: the target's (when `use-target-version` and it reported one),
/// else the configured pair. There is no built-in default; the error says what to do.
pub fn resolve_versions(cfg: &Config, pong: Option<&ServerInfo>) -> Result<Versions, String> {
    let from_target = pong
        .filter(|p| p.protocol > 0 && !p.version.is_empty())
        .map(|p| Versions {
            version: p.version.clone(),
            protocol: p.protocol,
        });
    let configured = match (&cfg.session.minecraft_version, cfg.session.protocol) {
        (Some(v), Some(p)) => Some(Versions {
            version: v.clone(),
            protocol: p,
        }),
        _ => None,
    };
    let picked = if cfg.session.use_target_version {
        from_target.or(configured)
    } else {
        configured
    };
    picked.ok_or_else(|| {
        format!(
            "cannot tell which Bedrock version and protocol to advertise: {}:{} did not report them (GET /v1/join or RakNet ping) and session.minecraft-version / session.protocol are not set. Start the target (Geyser) first, or set both keys in config.toml",
            cfg.target.host, cfg.target.port
        )
    })
}

/// Builds what is advertised from the last known version and, when it answered, the target's status.
pub fn merge_info(cfg: &Config, pong: Option<&ServerInfo>, fallback: &Versions) -> SessionInfo {
    let s = &cfg.session;
    let mut i = SessionInfo {
        host_name: s.host_name.clone(),
        world_name: s.world_name.clone(),
        players: s.players,
        max_players: s.max_players,
        game_mode: s.game_mode.clone(),
        version: fallback.version.clone(),
        protocol: fallback.protocol,
    };
    if let Some(p) = pong {
        if !p.motd.is_empty() {
            i.host_name = p.motd.clone();
        }
        i.world_name = if p.level_name.is_empty() {
            i.host_name.clone()
        } else {
            p.level_name.clone()
        };
        i.players = p.players;
        i.max_players = p.max_players;
        if ["Survival", "Creative", "Adventure"].contains(&p.game_mode.as_str()) {
            i.game_mode = p.game_mode.clone();
        }
        if s.use_target_version && p.protocol > 0 && !p.version.is_empty() {
            i.version = p.version.clone();
            i.protocol = p.protocol;
        }
    }
    i
}

fn probe_target(cfg: &Config, d: &Deps) -> Result<Option<Pong>, String> {
    relay::probe(
        d.http.as_ref(),
        &target_cfg(cfg),
        &rand::random::<u32>().to_string(),
        Duration::from_millis(cfg.target.ping_timeout_ms),
    )
}

/// Asks the target for its status: `GET /v1/join` first (that is also the check that it speaks
/// NetherNet signaling, reported as an event when `report`), then a RakNet ping.
fn query_target(cfg: &Config, d: &Deps, report: bool) -> Option<ServerInfo> {
    let probed = (report || cfg.target.query).then(|| probe_target(cfg, d));
    let target = format!("{}:{}", cfg.target.host, cfg.target.port);
    if report {
        match &probed {
            Some(Ok(p)) => d.log.event(
                "signaling_target_ok",
                json!({"target": target, "version": p.as_ref().map(|p| p.version.clone()), "protocol": p.as_ref().map(|p| p.protocol)}),
            ),
            Some(Err(e)) => d
                .log
                .event("signaling_target_unreachable", json!({"target": target, "reason": e})),
            None => {}
        }
    }
    if !cfg.target.query {
        return None;
    }
    match probed {
        Some(Ok(Some(p))) => return Some(pong_info(&p)),
        Some(Err(e)) => d.log.debug(&format!("target status request failed: {e}")),
        _ => {}
    }
    match d.pinger.ping(
        &cfg.target.host,
        cfg.target.port,
        Duration::from_millis(cfg.target.ping_timeout_ms),
    ) {
        Ok(i) => Some(i),
        Err(e) => {
            d.log
                .debug(&format!("target ping failed, using configured values: {e}"));
            None
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Task {
    Update,
    Presence,
    Friends,
    Expiry,
}

/// When each periodic job is next due.
pub struct Schedule {
    update: i64,
    presence: i64,
    friends: i64,
    expiry: i64,
    update_every: i64,
    friends_every: i64,
    expiry_every: i64,
    expiry_on: bool,
}

impl Schedule {
    pub fn new(now: i64, cfg: &Config, heartbeat: u64) -> Self {
        let (u, f, e) = (
            cfg.session.update_interval as i64,
            cfg.friends.update_interval as i64,
            cfg.friends.expiry_check as i64,
        );
        Schedule {
            update: now + u,
            presence: now + heartbeat as i64,
            friends: now + f,
            expiry: now + e,
            update_every: u,
            friends_every: f,
            expiry_every: e,
            expiry_on: cfg.friends.expiry_enabled,
        }
    }
    /// Returns the due jobs and reschedules them (presence is rescheduled via `presence_in`).
    pub fn take_due(&mut self, now: i64) -> Vec<Task> {
        let mut v = vec![];
        if now >= self.update {
            self.update = now + self.update_every;
            v.push(Task::Update);
        }
        if now >= self.presence {
            self.presence = i64::MAX;
            v.push(Task::Presence);
        }
        if now >= self.friends {
            self.friends = now + self.friends_every;
            v.push(Task::Friends);
        }
        if self.expiry_on && now >= self.expiry {
            self.expiry = now + self.expiry_every;
            v.push(Task::Expiry);
        }
        v
    }
    pub fn presence_in(&mut self, now: i64, secs: u64) {
        self.presence = now + secs as i64;
    }
    pub fn update_now(&mut self, now: i64) {
        self.update = now;
    }
}

enum Stop {
    Shutdown,
    Failed(SessionError),
}

pub fn run(mode: Mode, cfg: &Config, mut d: Deps) -> i32 {
    d.log.event(
        "starting",
        json!({"version": env!("CARGO_PKG_VERSION"), "mode": format!("{mode:?}").to_lowercase(), "target": format!("{}:{}", cfg.target.host, cfg.target.port)}),
    );
    let mut auth = match AuthManager::new(
        d.http.clone(),
        d.clock.clone(),
        d.store.clone(),
        // set from the resolved version before the first Minecraft services call (see `start`)
        cfg.session.minecraft_version.as_deref().unwrap_or(""),
    ) {
        Ok(a) => a,
        Err(e) => {
            d.log.event(
                "session_error",
                json!({"reason": format!("auth init: {e}")}),
            );
            d.log.event("stopped", json!({"reason": "internal"}));
            return exit::INTERNAL;
        }
    };
    let code = match mode {
        Mode::Status => status(cfg, &d, &mut auth),
        Mode::Setup => match sign_in(&d, &mut auth).and_then(|_| signed_in(&d, &mut auth)) {
            Ok(()) => exit::OK,
            Err(e) => fail(&d, &e),
        },
        Mode::Probe => match auth.probe_session() {
            Ok(lines) => {
                for l in lines {
                    d.log.event("log", json!({"message": l}));
                }
                exit::OK
            }
            Err(e) => fail(&d, &e),
        },
        Mode::Run | Mode::Once => service(mode, cfg, &mut d, auth),
    };
    d.log.event(
        "stopped",
        json!({"reason": if code == exit::OK { "shutdown" } else { "error" }, "code": code}),
    );
    code
}

fn fail(d: &Deps, e: &AuthError) -> i32 {
    d.log
        .event("session_error", json!({"reason": e.to_string()}));
    exit_for(e)
}

/// Device-code sign-in. The owner opens the URL and types the code; the code is not a secret.
fn sign_in(d: &Deps, auth: &mut AuthManager) -> Result<(), AuthError> {
    let dc = auth.device_code_start()?;
    d.log.event(
        "signin_required",
        json!({"code": dc.user_code, "url": dc.verification_uri, "expires_in": dc.expires_in}),
    );
    eprintln!(
        "To sign in, open {} and enter the code {}",
        dc.verification_uri, dc.user_code
    );
    auth.device_code_poll(&dc)
}

fn signed_in(d: &Deps, auth: &mut AuthManager) -> Result<(), AuthError> {
    let p = auth.profile()?;
    d.log
        .event("signed_in", json!({"gamertag": p.gamertag, "xuid": p.xuid}));
    Ok(())
}

fn status(cfg: &Config, d: &Deps, auth: &mut AuthManager) -> i32 {
    let mut v = json!({"has_login": auth.has_login()});
    let mut code = exit::OK;
    if auth.has_login() {
        match auth.profile() {
            Ok(p) => {
                v["signed_in"] = json!(true);
                v["gamertag"] = json!(p.gamertag);
                v["xuid"] = json!(p.xuid);
            }
            Err(e) => {
                v["signed_in"] = json!(false);
                v["error"] = json!(e.to_string());
                code = exit_for(&e);
            }
        }
    } else {
        v["signed_in"] = json!(false);
        code = exit::SIGN_IN;
    }
    v["target"] = match d.pinger.ping(
        &cfg.target.host,
        cfg.target.port,
        Duration::from_millis(cfg.target.ping_timeout_ms),
    ) {
        Ok(i) => {
            json!({"reachable": true, "motd": i.motd, "players": i.players, "max_players": i.max_players, "version": i.version, "protocol": i.protocol})
        }
        Err(e) => json!({"reachable": false, "error": e}),
    };
    v["target"]["signaling"] = match probe_target(cfg, d) {
        Ok(Some(p)) => json!({"ok": true, "version": p.version, "protocol": p.protocol}),
        Ok(None) => json!({"ok": true}),
        Err(e) => json!({"ok": false, "reason": e}),
    };
    d.log.event("status", v);
    code
}

fn service(mode: Mode, cfg: &Config, d: &mut Deps, mut auth: AuthManager) -> i32 {
    // Sign in first when there is no refresh token.
    if !auth.has_login() {
        if let Err(e) = sign_in(d, &mut auth) {
            return fail(d, &e);
        }
    }
    let (tx, rx) = channel::<RtaEvent>();
    let mut mgr = SessionManager::new(
        auth,
        d.clock.clone(),
        d.log.clone(),
        d.rta.clone(),
        tx,
        merge_info(
            cfg,
            None,
            &Versions {
                version: String::new(),
                protocol: 0,
            },
        ),
        cfg.session.hide_old_sessions,
    );
    let mut friends = FriendManager::new(cfg.friends.auto_friend, cfg.friends.initial_invite);
    let mut backoff = Backoff::new(5, 300);
    let mut announced = false;

    loop {
        let started = Instant::now();
        let outcome = start(
            cfg,
            d,
            &mut mgr,
            &mut friends,
            &mut announced,
            mode == Mode::Run,
        )
        .and_then(|mut sched| {
            if mode == Mode::Once {
                return Ok(());
            }
            serve(cfg, d, &mut mgr, &mut friends, &rx, &mut sched)
        });
        match outcome {
            Ok(_) | Err(Stop::Shutdown) => break,
            Err(Stop::Failed(e)) => {
                d.log
                    .event("session_error", json!({"reason": e.to_string()}));
                match &e {
                    SessionError::Auth(a) if account_fatal(a) => {
                        shutdown_all(d, &mut mgr);
                        return exit::ACCOUNT;
                    }
                    SessionError::Auth(AuthError::SignInRequired) => {
                        if let Err(a) = sign_in(d, &mut mgr.auth) {
                            shutdown_all(d, &mut mgr);
                            return fail(d, &a);
                        }
                        continue;
                    }
                    _ => {}
                }
                if mode == Mode::Once {
                    shutdown_all(d, &mut mgr);
                    return exit::PUBLISH;
                }
                if started.elapsed() > Duration::from_secs(120) {
                    backoff.reset();
                }
                let wait = backoff.next_delay();
                d.log.debug(&format!("retrying in {wait}s"));
                if !d.clock.sleep(wait) {
                    break;
                }
            }
        }
    }
    shutdown_all(d, &mut mgr);
    exit::OK
}

/// Stops the join relay (it reports `signaling_disconnected`) and closes the RTA websocket.
fn shutdown_all(d: &mut Deps, mgr: &mut SessionManager) {
    if let Some(r) = d.relay.take() {
        r.stop(Duration::from_secs(3));
    }
    mgr.shutdown();
}

/// Starts the join relay unless one is running. Like upstream this happens before the session is
/// published, and a relay that cannot start fails the (re)connect.
fn ensure_relay(cfg: &Config, d: &mut Deps, mgr: &mut SessionManager) -> Result<(), SessionError> {
    if d.relay.as_ref().is_some_and(|r| r.is_running()) {
        return Ok(());
    }
    let id = mgr.ensure_identity()?;
    let header = mgr.auth.mc_header()?;
    let params = RelayParams::new(id.to_string(), target_cfg(cfg), cfg.signaling.allow_ipv6);
    let h = relay::start(
        d.signaling.clone(),
        d.http.clone(),
        header,
        params,
        d.log.clone(),
    )
    .map_err(|e| SessionError::Other(format!("NetherNet signaling did not start: {e}")))?;
    d.relay = Some(h);
    Ok(())
}

fn start(
    cfg: &Config,
    d: &mut Deps,
    mgr: &mut SessionManager,
    friends: &mut FriendManager,
    announced: &mut bool,
    with_relay: bool,
) -> Result<Schedule, Stop> {
    if d.shutdown.is_set() {
        return Err(Stop::Shutdown);
    }
    let fail = |e: SessionError| Stop::Failed(e);
    let p = mgr.auth.profile().map_err(|e| fail(e.into()))?;
    if !*announced {
        d.log
            .event("signed_in", json!({"gamertag": p.gamertag, "xuid": p.xuid}));
        *announced = true;
    }
    if let Ok(r) = mgr.auth.call(
        Request::get("https://social.xboxlive.com/users/me/summary")
            .header("x-xbl-contract-version", "3"),
    ) {
        if let Some(n) = r
            .json::<Value>()
            .ok()
            .and_then(|v| v["targetFriendCount"].as_u64())
        {
            d.log.info(&format!("{} has {n} friends", p.gamertag));
        }
    }
    // Accept requests that arrived while offline, so friends can join right away.
    if let Err(e) = friends.accept_pending(&mut mgr.auth) {
        d.log.warn(&format!("could not check friend requests: {e}"));
    }
    process_friends(d, mgr, friends);

    let pong = query_target(cfg, d, true);
    let v = resolve_versions(cfg, pong.as_ref()).map_err(|e| fail(SessionError::Other(e)))?;
    let mut candidates = game_version_candidates(cfg, &v);
    let primary = candidates.remove(0);
    mgr.auth.set_game_version(&primary);
    mgr.auth.set_fallback_versions(candidates);
    mgr.info = merge_info(cfg, pong.as_ref(), &v);
    if with_relay {
        ensure_relay(cfg, d, mgr).map_err(fail)?;
    }
    mgr.publish().map_err(fail)?;
    let heartbeat = mgr.presence().unwrap_or_else(|e| {
        d.log.warn(&format!("presence failed: {e}"));
        crate::session::DEFAULT_HEARTBEAT
    });
    let (players, max) = mgr.players_advertised();
    d.log.event(
        "session_published",
        json!({"session_id": mgr.session_id(), "handle_id": mgr.handle_id, "players": players, "max_players": max, "version": mgr.info.version, "protocol": mgr.info.protocol}),
    );
    Ok(Schedule::new(d.clock.now(), cfg, heartbeat))
}

fn process_friends(d: &mut Deps, mgr: &mut SessionManager, friends: &mut FriendManager) {
    let now = d.clock.now();
    let sid = mgr.session_id().to_string();
    for ev in friends.process(&mut mgr.auth, now, &sid, &mut d.history) {
        let (name, p) = match ev {
            FriendEvent::Added(p) => ("friend_added", p),
            FriendEvent::RequestSent(p) => ("friend_request_sent", p),
            FriendEvent::Removed(p) => ("friend_removed", p),
            FriendEvent::Restricted(p) => ("friend_restricted", p),
            FriendEvent::ListFull(p) => ("friend_list_full", p),
        };
        d.log
            .event(name, json!({"xuid": p.xuid, "gamertag": p.gamertag}));
    }
}

fn serve(
    cfg: &Config,
    d: &mut Deps,
    mgr: &mut SessionManager,
    friends: &mut FriendManager,
    rx: &Receiver<RtaEvent>,
    sched: &mut Schedule,
) -> Result<(), Stop> {
    loop {
        if d.shutdown.is_set() {
            return Err(Stop::Shutdown);
        }
        if d.relay.as_ref().is_some_and(|r| !r.is_running()) {
            // Upstream re-creates the session when signaling is lost; the retry loop does that.
            d.relay = None;
            return Err(Stop::Failed(SessionError::Other(
                "NetherNet signaling connection lost".into(),
            )));
        }
        // Block on RTA events for one tick, then look at the timers.
        match rx.recv_timeout(d.tick) {
            Ok(RtaEvent::FriendRequests) => {
                if let Err(e) = friends.accept_pending(&mut mgr.auth) {
                    d.log
                        .warn(&format!("could not accept friend requests: {e}"));
                }
            }
            Ok(RtaEvent::SessionChanged) => {
                if let Err(e) = mgr.update_nonces() {
                    d.log.warn(&format!("nonce update failed: {e}"));
                }
            }
            // The socket died: refresh now, which reconnects it.
            Ok(RtaEvent::Closed) => sched.update_now(d.clock.now()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(Stop::Shutdown),
        }
        let now = d.clock.now();
        for t in sched.take_due(now) {
            match t {
                Task::Update => {
                    let last = Versions {
                        version: mgr.info.version.clone(),
                        protocol: mgr.info.protocol,
                    };
                    let info = merge_info(cfg, query_target(cfg, d, false).as_ref(), &last);
                    mgr.update(info).map_err(Stop::Failed)?;
                }
                Task::Presence => {
                    let secs = mgr.presence().map_err(Stop::Failed)?;
                    sched.presence_in(now, secs);
                }
                Task::Friends => {
                    if let Err(e) = friends.accept_pending(&mut mgr.auth) {
                        d.log.warn(&format!("could not check friend requests: {e}"));
                    }
                }
                Task::Expiry => {
                    if let Err(e) = friends.run_expiry(
                        &mut mgr.auth,
                        &mut d.history,
                        now,
                        cfg.friends.expiry_days,
                    ) {
                        d.log.warn(&format!("friend expiry check failed: {e}"));
                    }
                }
            }
        }
        process_friends(d, mgr, friends);
        mgr.close_due_sessions();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::tests::{logged_in_persist, scripted};
    use crate::http::{fake::FakeHttp, Response};
    use crate::raknet::FakePinger;
    use crate::rta::fake::FakeRta;
    use crate::signaling::fake::FakeConnector;
    use crate::store::MemStore;
    use crate::util::{events, test_log, FakeClock};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// Auth hosts answer like the real ones; Xbox session/social hosts are scripted by `xbox`.
    fn http(xbox: impl Fn(&Request) -> Response + Send + 'static) -> Arc<FakeHttp> {
        let auth = scripted();
        FakeHttp::new(move |r| {
            let u = &r.url;
            if u.contains("login.live.com")
                || u.contains("auth.xboxlive.com")
                || u.contains("sisu.")
                || u.contains("playfabapi")
                || u.contains("minecraft-services")
                || u.contains("profile.xboxlive")
            {
                use crate::http::Http;
                auth.send(r.clone()).unwrap()
            } else {
                xbox(r)
            }
        })
    }

    /// What the target answers to GET /v1/join; mirrors `pong()`.
    const POOL: &str = r#"{"name":"Perforizon","protocol":900,"version":"1.22.0","level":"World","players":2,"maxPlayers":50,"gameType":1}"#;

    fn xbox_ok(r: &Request) -> Response {
        match (r.method, r.url.as_str()) {
            ("PUT", u) if u.contains("/sessions/") => {
                Response::new(200, r#"{"members":{"me":{}}}"#)
            }
            ("POST", u) if u.ends_with("/handles") => Response::new(200, r#"{"id":"H1"}"#),
            ("POST", u) if u.contains("userpresence") => {
                Response::new(200, "").with_header("X-Heartbeat-After", "300")
            }
            ("GET", u) if u.contains("friendrequests") => {
                Response::new(200, r#"{"people":[{"xuid":"777","gamertag":"Friend"}]}"#)
            }
            ("PUT", u) if u.contains("/friends/v2/") => Response::new(200, r#"{"isFriend":true}"#),
            ("GET", u) if u.contains("summary") => Response::new(200, r#"{"targetFriendCount":3}"#),
            ("GET", u) if u.contains("/v1/join") => Response::new(200, POOL),
            _ => Response::new(404, ""),
        }
    }

    struct T {
        d: Deps,
        buf: Arc<Mutex<Vec<u8>>>,
        clock: Arc<FakeClock>,
        store: Arc<MemStore>,
        rta: Arc<FakeRta>,
        conn: Arc<FakeConnector>,
    }

    fn deps(h: Arc<FakeHttp>, logged_in: bool, pong: Result<ServerInfo, String>) -> T {
        let clock = FakeClock::new(1_800_000_000);
        let (log, buf) = test_log(clock.clone());
        let store = Arc::new(MemStore::default());
        if logged_in {
            *store.0.lock().unwrap() = Some(logged_in_persist());
        }
        let rta = FakeRta::new();
        let conn = FakeConnector::auto();
        let d = Deps {
            http: h,
            clock: clock.clone(),
            store: store.clone(),
            rta: rta.clone(),
            signaling: conn.clone(),
            pinger: Arc::new(FakePinger(Mutex::new(pong))),
            log,
            shutdown: Shutdown::new(),
            history: PlayerHistory::in_memory(),
            relay: None,
            tick: Duration::from_millis(1),
        };
        T {
            d,
            buf,
            clock,
            store,
            rta,
            conn,
        }
    }

    fn pong() -> ServerInfo {
        ServerInfo {
            motd: "Perforizon".into(),
            protocol: 900,
            version: "1.22.0".into(),
            players: 2,
            max_players: 50,
            level_name: "World".into(),
            game_mode: "Creative".into(),
        }
    }

    fn names(buf: &Arc<Mutex<Vec<u8>>>) -> Vec<String> {
        events(buf)
            .iter()
            .map(|e| e["event"].as_str().unwrap().to_string())
            .filter(|n| n != "log")
            .collect()
    }

    #[test]
    fn once_publishes_and_reports_events_in_order() {
        let t = deps(http(xbox_ok), true, Ok(pong()));
        let (buf, rta) = (t.buf.clone(), t.rta.clone());
        let code = run(Mode::Once, &Config::default(), t.d);
        assert_eq!(code, exit::OK);
        assert_eq!(
            names(&buf),
            [
                "starting",
                "signed_in",
                "friend_added",
                "signaling_target_ok",
                "session_published",
                "stopped"
            ]
        );
        let ev = events(&buf);
        let pubd = ev
            .iter()
            .find(|e| e["event"] == "session_published")
            .unwrap();
        assert_eq!(pubd["players"], 2);
        assert_eq!(pubd["max_players"], 50);
        assert_eq!(pubd["protocol"], 900, "target version wins");
        assert_eq!(
            ev.iter().find(|e| e["event"] == "signed_in").unwrap()["gamertag"],
            "TestTag"
        );
        assert!(!rta.open.load(Ordering::SeqCst), "websocket closed on exit");
    }

    #[test]
    fn once_without_login_asks_for_device_code_then_publishes() {
        let polls = Arc::new(AtomicUsize::new(0));
        let p2 = polls.clone();
        let h = FakeHttp::new(move |r| {
            if r.url.contains("oauth20_connect") {
                return Response::new(
                    200,
                    r#"{"device_code":"DC","user_code":"WXYZ-1234","verification_uri":"https://www.microsoft.com/link","expires_in":900,"interval":5}"#,
                );
            }
            if r.url.contains("oauth20_token") && r.body.windows(11).any(|w| w == b"device_code") {
                return if p2.fetch_add(1, Ordering::SeqCst) == 0 {
                    Response::new(400, r#"{"error":"authorization_pending"}"#)
                } else {
                    Response::new(
                        200,
                        r#"{"access_token":"A","refresh_token":"R","expires_in":3600}"#,
                    )
                };
            }
            use crate::http::Http;
            http(xbox_ok).send(r.clone()).unwrap()
        });
        let t = deps(h, false, Err("down".into()));
        let (buf, store) = (t.buf.clone(), t.store.clone());
        assert_eq!(run(Mode::Once, &Config::default(), t.d), exit::OK);
        let ev = events(&buf);
        let sr = ev.iter().find(|e| e["event"] == "signin_required").unwrap();
        assert_eq!(sr["code"], "WXYZ-1234");
        assert_eq!(sr["url"], "https://www.microsoft.com/link");
        assert!(names(&buf).contains(&"session_published".to_string()));
        assert!(store
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .msa_refresh
            .is_some());
    }

    #[test]
    fn secrets_never_reach_the_log() {
        let t = deps(http(xbox_ok), true, Ok(pong()));
        let buf = t.buf.clone();
        run(Mode::Once, &Config::default(), t.d);
        let all = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
        for secret in [
            "MSA-ACCESS",
            "MSA-REFRESH",
            "XSTS-XBL",
            "XSTS-PF",
            "PFTICKET",
            "DEVTOK",
            "USERTOK",
            "TITLETOK",
            "MCToken",
        ] {
            assert!(!all.contains(secret), "{secret} leaked into the log");
        }
    }

    #[test]
    fn once_publish_failure_exits_5_with_session_error() {
        let t = deps(
            http(|r| {
                if r.method == "PUT" && r.url.contains("/sessions/") {
                    Response::new(500, "boom")
                } else {
                    xbox_ok(r)
                }
            }),
            true,
            Err("x".into()),
        );
        let buf = t.buf.clone();
        assert_eq!(run(Mode::Once, &Config::default(), t.d), exit::PUBLISH);
        let ev = events(&buf);
        let e = ev.iter().find(|e| e["event"] == "session_error").unwrap();
        assert!(e["reason"].as_str().unwrap().contains("500"));
        assert_eq!(names(&buf).last().unwrap(), "stopped");
    }

    #[test]
    fn age_verification_is_an_account_error() {
        let h = FakeHttp::new(|r| {
            use crate::http::Http;
            if r.url.contains("xsts/authorize") {
                return Response::new(401, r#"{"XErr":2148916236}"#);
            }
            scripted().send(r.clone()).unwrap()
        });
        let t = deps(h, true, Err("x".into()));
        assert_eq!(run(Mode::Run, &Config::default(), t.d), exit::ACCOUNT);
    }

    #[test]
    fn run_retries_with_backoff_until_shutdown() {
        // Every publish fails; the clock stops the run after 3 backoff sleeps.
        struct StopAfter(Arc<FakeClock>, Arc<Shutdown>, AtomicUsize);
        impl Clock for StopAfter {
            fn now(&self) -> i64 {
                self.0.now()
            }
            fn sleep(&self, s: u64) -> bool {
                self.0.sleep(s);
                if self.2.fetch_add(1, Ordering::SeqCst) + 1 >= 3 {
                    self.1.request();
                    return false;
                }
                true
            }
        }
        let mut t = deps(
            http(|r| {
                if r.method == "PUT" {
                    Response::new(503, "")
                } else {
                    xbox_ok(r)
                }
            }),
            true,
            Err("x".into()),
        );
        let clock = Arc::new(StopAfter(
            t.clock.clone(),
            t.d.shutdown.clone(),
            AtomicUsize::new(0),
        ));
        // the logger and auth keep the plain fake clock; only the service loop uses the stopping one
        t.d.clock = clock;
        assert_eq!(run(Mode::Run, &Config::default(), t.d), exit::OK);
        assert_eq!(*t.clock.sleeps.lock().unwrap(), vec![5, 10, 20]);
        let errs = events(&t.buf)
            .iter()
            .filter(|e| e["event"] == "session_error")
            .count();
        assert_eq!(errs, 3);
    }

    #[test]
    fn status_reports_target_and_login() {
        let t = deps(http(xbox_ok), true, Ok(pong()));
        let buf = t.buf.clone();
        assert_eq!(run(Mode::Status, &Config::default(), t.d), exit::OK);
        let ev = events(&buf);
        let s = ev.iter().find(|e| e["event"] == "status").unwrap();
        assert_eq!(s["signed_in"], true);
        assert_eq!(s["target"]["reachable"], true);
        assert_eq!(s["target"]["players"], 2);
        let t = deps(http(xbox_ok), false, Err("down".into()));
        let buf = t.buf.clone();
        assert_eq!(run(Mode::Status, &Config::default(), t.d), exit::SIGN_IN);
        assert_eq!(
            events(&buf)
                .iter()
                .find(|e| e["event"] == "status")
                .unwrap()["target"]["reachable"],
            false
        );
    }

    #[test]
    fn merge_info_prefers_pong_and_falls_back_to_config() {
        let cfg = Config::default();
        let fb = Versions {
            version: "1.0.0".into(),
            protocol: 2225,
        };
        let i = merge_info(&cfg, Some(&pong()), &fb);
        assert_eq!(
            (
                i.host_name.as_str(),
                i.world_name.as_str(),
                i.players,
                i.game_mode.as_str(),
                i.protocol
            ),
            ("Perforizon", "World", 2, "Creative", 900)
        );
        let i = merge_info(&cfg, None, &fb);
        assert_eq!(
            (i.protocol, i.version.as_str(), i.max_players),
            (2225, "1.0.0", 20)
        );
        let mut c2 = Config::default();
        c2.session.use_target_version = false;
        assert_eq!(merge_info(&c2, Some(&pong()), &fb).protocol, 2225);
        let mut odd = pong();
        odd.game_mode = "Hardcore".into();
        odd.level_name = "".into();
        let i = merge_info(&cfg, Some(&odd), &fb);
        assert_eq!(
            (i.game_mode.as_str(), i.world_name.as_str()),
            ("Survival", "Perforizon")
        );
    }

    #[test]
    fn schedule_fires_each_job_at_its_interval() {
        let cfg = Config::default();
        let mut s = Schedule::new(1000, &cfg, 300);
        assert!(s.take_due(1000).is_empty());
        assert_eq!(s.take_due(1030), vec![Task::Update]);
        assert!(s.take_due(1059).is_empty());
        assert_eq!(s.take_due(1060), vec![Task::Update, Task::Friends]);
        assert_eq!(
            s.take_due(1300),
            vec![Task::Update, Task::Presence, Task::Friends]
        );
        assert!(
            !s.take_due(1301).contains(&Task::Presence),
            "presence waits for presence_in"
        );
        s.presence_in(1301, 120);
        assert!(s.take_due(1421).contains(&Task::Presence));
        // expiry only when enabled
        assert!(!s.take_due(100_000).contains(&Task::Expiry));
        let mut c = Config::default();
        c.friends.expiry_enabled = true;
        let mut s = Schedule::new(0, &c, 300);
        assert!(s.take_due(1800).contains(&Task::Expiry));
    }

    #[test]
    fn run_mode_serves_until_shutdown_and_closes_the_websocket() {
        let t = deps(http(xbox_ok), true, Ok(pong()));
        let (buf, rta, sd) = (t.buf.clone(), t.rta.clone(), t.d.shutdown.clone());
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            sd.request();
        });
        assert_eq!(run(Mode::Run, &Config::default(), t.d), exit::OK);
        h.join().unwrap();
        assert_eq!(
            names(&buf),
            [
                "starting",
                "signed_in",
                "friend_added",
                "signaling_target_ok",
                "signaling_connected",
                "session_published",
                "signaling_disconnected",
                "stopped"
            ]
        );
        assert!(!rta.open.load(Ordering::SeqCst));
    }

    fn kinds(buf: &Arc<Mutex<Vec<u8>>>, name: &str) -> Vec<Value> {
        events(buf)
            .into_iter()
            .filter(|e| e["event"] == name)
            .collect()
    }

    fn no_status(r: &Request) -> Response {
        if r.url.contains("/v1/join") {
            Response::new(404, "")
        } else {
            xbox_ok(r)
        }
    }

    #[test]
    fn version_comes_from_the_target_then_the_config_and_never_from_a_default() {
        let cfg = Config::default();
        let p = pong_info(&Pong::parse(POOL).unwrap());
        assert_eq!(
            resolve_versions(&cfg, Some(&p)).unwrap(),
            Versions {
                version: "1.22.0".into(),
                protocol: 900
            }
        );
        let e = resolve_versions(&cfg, None).unwrap_err();
        assert!(
            e.contains("session.minecraft-version") && e.contains("127.0.0.1:19132"),
            "{e}"
        );
        let mut c = Config::default();
        c.session.minecraft_version = Some("1.9.9".into());
        c.session.protocol = Some(7);
        assert_eq!(resolve_versions(&c, None).unwrap().protocol, 7);
        assert_eq!(
            resolve_versions(&c, Some(&p)).unwrap().protocol,
            900,
            "target wins by default"
        );
        c.session.use_target_version = false;
        assert_eq!(resolve_versions(&c, Some(&p)).unwrap().protocol, 7);
        let zero = ServerInfo { protocol: 0, ..p };
        assert!(resolve_versions(&Config::default(), Some(&zero)).is_err());
    }

    #[test]
    fn target_without_version_and_no_config_fails_the_publish_with_an_explanation() {
        let t = deps(http(no_status), true, Err("down".into()));
        let buf = t.buf.clone();
        assert_eq!(run(Mode::Once, &Config::default(), t.d), exit::PUBLISH);
        let ev = kinds(&buf, "signaling_target_unreachable");
        assert!(ev[0]["reason"]
            .as_str()
            .unwrap()
            .contains("does not serve NetherNet"));
        let e = kinds(&buf, "session_error");
        assert!(e[0]["reason"]
            .as_str()
            .unwrap()
            .contains("session.minecraft-version"));
        assert!(kinds(&buf, "session_published").is_empty());
    }

    #[test]
    fn raknet_ping_is_the_fallback_status_and_configured_version_works_without_target() {
        let t = deps(http(no_status), true, Ok(pong()));
        let buf = t.buf.clone();
        assert_eq!(run(Mode::Once, &Config::default(), t.d), exit::OK);
        assert_eq!(
            kinds(&buf, "session_published")[0]["protocol"],
            900,
            "from the RakNet pong"
        );
        let mut cfg = Config::default();
        cfg.session.minecraft_version = Some("1.5.5".into());
        cfg.session.protocol = Some(55);
        let t = deps(http(no_status), true, Err("down".into()));
        let buf = t.buf.clone();
        assert_eq!(run(Mode::Once, &cfg, t.d), exit::OK);
        let p = &kinds(&buf, "session_published")[0];
        assert_eq!(
            (p["version"].as_str(), p["protocol"].as_u64()),
            (Some("1.5.5"), Some(55))
        );
    }

    #[test]
    fn run_mode_starts_the_relay_before_publishing_and_once_does_not() {
        let t = deps(http(xbox_ok), true, Ok(pong()));
        let (buf, conn, sd) = (t.buf.clone(), t.conn.clone(), t.d.shutdown.clone());
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            sd.request();
        });
        assert_eq!(run(Mode::Run, &Config::default(), t.d), exit::OK);
        h.join().unwrap();
        let sc = kinds(&buf, "signaling_connected");
        assert_eq!(sc.len(), 1);
        assert!(sc[0]["network_id"].as_str().unwrap().parse::<u64>().is_ok());
        assert_eq!(conn.made.lock().unwrap().len(), 1);
        assert_eq!(
            kinds(&buf, "signaling_disconnected")[0]["reason"],
            "stopped"
        );
        assert!(conn.made.lock().unwrap()[0].closed.load(Ordering::SeqCst));

        let t = deps(http(xbox_ok), true, Ok(pong()));
        let conn = t.conn.clone();
        assert_eq!(run(Mode::Once, &Config::default(), t.d), exit::OK);
        assert!(conn.made.lock().unwrap().is_empty());
    }

    /// Stops the run after the first backoff sleep.
    struct StopAfterOne(Arc<FakeClock>, Arc<Shutdown>);
    impl Clock for StopAfterOne {
        fn now(&self) -> i64 {
            self.0.now()
        }
        fn sleep(&self, s: u64) -> bool {
            self.0.sleep(s);
            self.1.request();
            false
        }
    }

    #[test]
    fn signaling_that_cannot_start_blocks_publishing() {
        let t = deps(http(xbox_ok), true, Ok(pong()));
        t.conn.fail.store(true, Ordering::SeqCst);
        let (buf, clock, sd) = (t.buf.clone(), t.clock.clone(), t.d.shutdown.clone());
        let mut d = t.d;
        d.clock = Arc::new(StopAfterOne(clock, sd));
        assert_eq!(run(Mode::Run, &Config::default(), d), exit::OK);
        let e = kinds(&buf, "session_error");
        assert!(
            e[0]["reason"]
                .as_str()
                .unwrap()
                .contains("signaling did not start"),
            "{e:?}"
        );
        assert!(kinds(&buf, "session_published").is_empty());
    }

    #[test]
    fn a_socket_that_dies_while_serving_is_reconnected() {
        let t = deps(http(xbox_ok), true, Ok(pong()));
        let (buf, conn, sd) = (t.buf.clone(), t.conn.clone(), t.d.shutdown.clone());
        let c2 = conn.clone();
        let h = std::thread::spawn(move || {
            for _ in 0..600 {
                if let Some(tr) = c2.made.lock().unwrap().first() {
                    tr.push_err("connection reset");
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            for _ in 0..1000 {
                if c2.made.lock().unwrap().len() >= 2 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            sd.request();
        });
        assert_eq!(run(Mode::Run, &Config::default(), t.d), exit::OK);
        h.join().unwrap();
        assert!(
            conn.made.lock().unwrap().len() >= 2,
            "relay was started again"
        );
        assert_eq!(
            kinds(&buf, "signaling_disconnected")[0]["reason"],
            "connection reset"
        );
        assert!(kinds(&buf, "session_error")[0]["reason"]
            .as_str()
            .unwrap()
            .contains("signaling connection lost"));
    }

    #[test]
    fn exit_codes_map_auth_errors() {
        assert_eq!(exit_for(&AuthError::SignInRequired), exit::SIGN_IN);
        assert_eq!(exit_for(&AuthError::Expired), exit::SIGN_IN);
        assert_eq!(exit_for(&AuthError::AgeVerification), exit::ACCOUNT);
        assert_eq!(exit_for(&AuthError::Http("x".into())), exit::INTERNAL);
    }
    #[test]
    fn game_version_candidates_put_the_known_codec_version_before_the_reported_one() {
        let cfg = Config::default();
        let v = Versions {
            version: "26.66".into(),
            protocol: 2225,
        };
        assert_eq!(
            game_version_candidates(&cfg, &v),
            vec![
                "1.21.100".to_string(),
                "26.60".to_string(),
                "26.66".to_string()
            ]
        );
        let mut cfg = Config::default();
        cfg.session.auth_game_version = Some("26.61".into());
        assert_eq!(game_version_candidates(&cfg, &v)[0], "26.61".to_string());
        let other = Versions {
            version: "27.10".into(),
            protocol: 3000,
        };
        assert_eq!(
            game_version_candidates(&Config::default(), &other),
            vec!["1.21.100".to_string(), "27.10".to_string()]
        );
    }
}
