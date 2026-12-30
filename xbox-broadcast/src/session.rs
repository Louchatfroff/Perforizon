// Copyright (C) rtm516, na4ma4, Tim203, Pierpaolo Coletta, Kas-tle, Marc Simon, Daniel Norris, Clement Raynaud, SilverServerT, Saturn, chris (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! Xbox session directory: create/update the MinecraftLobby session, activity handle,
//! presence heartbeat, member nonces and rotation.
//!
//! Ported from MCXboxBroadcast `SessionManagerCore`, `SessionManager`, `SessionInfo`,
//! `ExpandedSessionInfo` and the `models.session` records. Part of perforizon-xbox-broadcast, GPL-3.0-only.
//!
//! The published session is a NetherNet session: ConnectionType 7, empty HostIpAddress, port 0,
//! a random NetherNetId and the account's PmsgId. Joining needs the signaling relay (see README).

use crate::auth::{AuthError, AuthManager};
use crate::http::{Request, Response};
use crate::rta::{RtaConn, RtaConnector, RtaEvent};
use crate::util::{Clock, Log};
use rand::Rng;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub const SCID: &str = "4fc10100-5f7a-4470-899b-280835760c07";
pub const TEMPLATE: &str = "MinecraftLobby";
pub const TITLE_ID: &str = "896928775";
pub const HANDLES_URL: &str = "https://sessiondirectory.xboxlive.com/handles";
/// The template allows 30 members; rotate before it is full.
pub const ROTATE_MEMBER_COUNT: usize = 28;
pub const ROTATE_GRACE_SECS: i64 = 30;
pub const DEFAULT_HEARTBEAT: u64 = 300;

pub fn session_url(id: &str) -> String {
    format!("https://sessiondirectory.xboxlive.com/serviceconfigs/{SCID}/sessionTemplates/{TEMPLATE}/sessions/{id}")
}

#[derive(Debug)]
pub enum SessionError {
    Auth(AuthError),
    Other(String),
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::Auth(e) => e.fmt(f),
            SessionError::Other(s) => f.write_str(s),
        }
    }
}

impl From<AuthError> for SessionError {
    fn from(e: AuthError) -> Self {
        SessionError::Auth(e)
    }
}

fn status_err(what: &str, r: &Response) -> SessionError {
    let mut body = r.text();
    body.truncate(200);
    SessionError::Other(format!("{what}: status {} {body}", r.status))
}

/// What is advertised: host/world text, counts, mode and the game version.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionInfo {
    pub host_name: String,
    pub world_name: String,
    pub players: u32,
    pub max_players: u32,
    pub game_mode: String,
    pub version: String,
    pub protocol: u32,
}

/// Removes section-sign colour codes (`§` plus one word character) and trims, like upstream.
pub fn strip_colors(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\u{a7}' {
            it.next();
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

impl SessionInfo {
    fn host(&self) -> String {
        let h = strip_colors(&self.host_name);
        if h.is_empty() {
            "MCXboxBroadcast".into()
        } else {
            h
        }
    }
    fn world(&self) -> String {
        let w = strip_colors(&self.world_name);
        if w.is_empty() {
            self.host()
        } else {
            w
        }
    }
    /// At least 1 so the join button shows on newer clients.
    fn players(&self) -> u32 {
        self.players.max(1)
    }
    /// Always above the player count so the server never shows as full.
    fn max_players(&self) -> u32 {
        if self.max_players <= self.players() {
            self.players() + 1
        } else {
            self.max_players
        }
    }
}

/// Everything that identifies this broadcast and goes into the session document.
#[derive(Debug, Clone)]
pub struct Identity {
    pub xuid: String,
    pub connection_id: String,
    pub nethernet_id: u64,
    pub pmsg_id: String,
}

/// The PUT body for the session, exactly the shape of upstream's `CreateSessionRequest`.
pub fn create_session_body(
    info: &SessionInfo,
    id: &Identity,
    nonces: &BTreeMap<String, String>,
    subscription_id: &str,
) -> Value {
    json!({
        "members": {"me": {
            "constants": {"system": {"xuid": id.xuid, "initialize": true}},
            "properties": {"system": {
                "active": true,
                "connection": id.connection_id,
                "subscription": {"id": subscription_id, "changeTypes": ["everything"]},
            }},
        }},
        "properties": {
            "system": {"joinRestriction": "followed", "readRestriction": "followed", "closed": false},
            "custom": {
                "BroadcastSetting": 3,
                "CrossPlayDisabled": false,
                "Joinability": "joinable_by_friends",
                "LanGame": false,
                "MaxMemberCount": info.max_players(),
                "MemberCount": info.players(),
                "OnlineCrossPlatformGame": true,
                "SupportedConnections": [{
                    "ConnectionType": 7,
                    "HostIpAddress": "",
                    "HostPort": 0,
                    "NetherNetId": id.nethernet_id,
                    "PmsgId": id.pmsg_id,
                }],
                "TitleId": 0,
                "TransportLayer": 2,
                "levelId": "level",
                "hostName": info.host(),
                "ownerId": id.xuid,
                "rakNetGUID": "",
                "worldName": info.world(),
                "worldType": info.game_mode,
                "protocol": info.protocol,
                "version": info.version,
                "isEditorWorld": false,
                "isHardcore": false,
                "nonces": nonces,
            },
        },
    })
}

pub fn close_body(hide: bool) -> Value {
    let mut props = json!({"system": {"joinRestriction": "followed", "readRestriction": "followed", "closed": true}});
    if hide {
        props["custom"] = json!({"BroadcastSetting": 1, "Joinability": "invite_only"});
    }
    json!({"properties": props})
}

pub struct SessionManager {
    pub auth: AuthManager,
    clock: Arc<dyn Clock>,
    log: Arc<Log>,
    rta: Arc<dyn RtaConnector>,
    events: Sender<RtaEvent>,
    conn: Option<Box<dyn RtaConn>>,
    hide_old: bool,
    pub info: SessionInfo,
    id: Option<Identity>,
    session_id: String,
    nonces: BTreeMap<String, String>,
    pub handle_id: Option<String>,
    pending_close: Vec<(i64, String)>,
}

fn new_session_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl SessionManager {
    pub fn new(
        auth: AuthManager,
        clock: Arc<dyn Clock>,
        log: Arc<Log>,
        rta: Arc<dyn RtaConnector>,
        events: Sender<RtaEvent>,
        info: SessionInfo,
        hide_old: bool,
    ) -> Self {
        SessionManager {
            auth,
            clock,
            log,
            rta,
            events,
            conn: None,
            hide_old,
            info,
            id: None,
            session_id: new_session_id(),
            nonces: BTreeMap::new(),
            handle_id: None,
            pending_close: vec![],
        }
    }

    /// Opens the RTA socket if needed so the identity exists, and returns our NetherNet id
    /// (the id clients address their join offers to). Upstream starts signaling at this point,
    /// before the session is published.
    pub fn ensure_identity(&mut self) -> Result<u64, SessionError> {
        self.ensure_rta()?;
        Ok(self
            .id
            .as_ref()
            .expect("identity set by ensure_rta")
            .nethernet_id)
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }
    pub fn players_advertised(&self) -> (u32, u32) {
        (self.info.players(), self.info.max_players())
    }

    /// Opens the RTA socket if there is none or it died. Returns true when a new one was made.
    fn ensure_rta(&mut self) -> Result<bool, SessionError> {
        if self.conn.as_ref().is_some_and(|c| c.is_open()) {
            return Ok(false);
        }
        if let Some(mut c) = self.conn.take() {
            c.close();
        }
        let xuid = self.auth.profile()?.xuid;
        let header = self.auth.xbl_header()?;
        let conn = self
            .rta
            .connect(&header, &xuid, self.events.clone())
            .map_err(SessionError::Other)?;
        let connection_id = conn.connection_id();
        self.conn = Some(conn);
        match &mut self.id {
            Some(i) => i.connection_id = connection_id,
            None => {
                let pmsg_id = self.auth.pmid()?;
                self.id = Some(Identity {
                    xuid,
                    connection_id,
                    nethernet_id: rand::thread_rng().gen_range(1..i64::MAX as u64),
                    pmsg_id,
                });
            }
        }
        Ok(true)
    }

    /// Creates the session and its activity handle, then starts presence.
    pub fn publish(&mut self) -> Result<(), SessionError> {
        // A fresh session cannot be full; not checking also stops rotation from recursing.
        self.put_session(false)?;
        self.create_handle()?;
        Ok(())
    }

    fn put_session(&mut self, check_members: bool) -> Result<(), SessionError> {
        if self.ensure_rta()? {
            self.log.debug("RTA websocket (re)connected");
        }
        let body = create_session_body(
            &self.info,
            self.id.as_ref().expect("identity set by ensure_rta"),
            &self.nonces,
            &new_session_id(),
        );
        let r = self.auth.call(
            Request::put(session_url(&self.session_id))
                .header("x-xbl-contract-version", "107")
                .json(&body),
        )?;
        if r.status != 200 && r.status != 201 {
            return Err(status_err("session update", &r));
        }
        let v: Value = r.json().map_err(SessionError::Other)?;
        let members = v["members"].as_object().map_or(0, |m| m.len());
        if check_members {
            self.check_member_count(members)?;
        }
        Ok(())
    }

    fn create_handle(&mut self) -> Result<(), SessionError> {
        let body = json!({"version": 1, "type": "activity", "sessionRef": {"scid": SCID, "templateName": TEMPLATE, "name": self.session_id}});
        let r = self.auth.call(
            Request::post(HANDLES_URL)
                .header("x-xbl-contract-version", "107")
                .json(&body),
        )?;
        if r.status != 200 && r.status != 201 {
            return Err(status_err("create handle", &r));
        }
        self.handle_id = r
            .json::<Value>()
            .ok()
            .and_then(|v| v["id"].as_str().map(str::to_string));
        Ok(())
    }

    /// Pushes the current info (fresh counts, MOTD) to the session.
    pub fn update(&mut self, info: SessionInfo) -> Result<(), SessionError> {
        self.info = info;
        self.put_session(true)
    }

    fn check_member_count(&mut self, members: usize) -> Result<(), SessionError> {
        if members < ROTATE_MEMBER_COUNT {
            return Ok(());
        }
        self.log
            .info(&format!("Rotating session due to {members}/30 members"));
        self.rotate()
    }

    /// Swaps to a new session id + handle; the old one is closed after the grace period.
    fn rotate(&mut self) -> Result<(), SessionError> {
        let old = std::mem::replace(&mut self.session_id, new_session_id());
        self.nonces.clear();
        match self.publish() {
            Ok(()) => {
                self.pending_close
                    .push((self.clock.now() + ROTATE_GRACE_SECS, old));
                Ok(())
            }
            Err(e) => {
                self.session_id = old;
                Err(e)
            }
        }
    }

    /// Closes rotated-out sessions whose grace period is over.
    pub fn close_due_sessions(&mut self) {
        let now = self.clock.now();
        let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending_close)
            .into_iter()
            .partition(|(t, _)| *t <= now);
        self.pending_close = rest;
        for (_, id) in due {
            let r = self.auth.call(
                Request::put(session_url(&id))
                    .header("x-xbl-contract-version", "107")
                    .json(&close_body(self.hide_old)),
            );
            match r {
                Ok(r) if r.status == 200 || r.status == 201 => {
                    self.log.debug(&format!("Closed old session {id}"))
                }
                Ok(r) => self.log.warn(&format!(
                    "Failed to close old session {id}: status {}",
                    r.status
                )),
                Err(e) => self
                    .log
                    .warn(&format!("Failed to close old session {id}: {e}")),
            }
        }
    }

    /// Gives every new member a random nonce, drops the stale ones, and PUTs if anything changed.
    pub fn update_nonces(&mut self) -> Result<(), SessionError> {
        let own = self.id.as_ref().map(|i| i.xuid.clone()).unwrap_or_default();
        let r = self.auth.call(
            Request::get(session_url(&self.session_id)).header("x-xbl-contract-version", "107"),
        )?;
        if !r.ok() {
            return Err(status_err("get session for nonces", &r));
        }
        let v: Value = r.json().map_err(SessionError::Other)?;
        let members = v["members"]
            .as_object()
            .ok_or_else(|| SessionError::Other("session has no members".into()))?;
        let mut active: BTreeSet<String> = members
            .values()
            .filter_map(|m| {
                m["constants"]["system"]["xuid"]
                    .as_str()
                    .map(str::to_string)
            })
            .collect();
        active.remove(&own);
        let before = self.nonces.len();
        self.nonces.retain(|k, _| active.contains(k));
        let mut changed = self.nonces.len() != before;
        for x in active {
            self.nonces.entry(x).or_insert_with(|| {
                changed = true;
                let b: [u8; 8] = rand::thread_rng().gen();
                b.iter().map(|b| format!("{b:02x}")).collect()
            });
        }
        if changed {
            self.put_session(true)
        } else {
            self.check_member_count(members.len())
        }
    }

    /// Posts the presence heartbeat; returns when to send the next one (seconds).
    pub fn presence(&mut self) -> Result<u64, SessionError> {
        let xuid = self.auth.profile()?.xuid;
        let url = format!(
            "https://userpresence.xboxlive.com/users/xuid({xuid})/devices/current/titles/current"
        );
        let r = self.auth.call(
            Request::post(url)
                .header("x-xbl-contract-version", "3")
                .json(&json!({"state": "active"})),
        )?;
        if r.status != 200 {
            return Err(status_err("presence", &r));
        }
        Ok(r.header("X-Heartbeat-After")
            .and_then(|h| h.trim().parse().ok())
            .unwrap_or(DEFAULT_HEARTBEAT))
    }

    pub fn shutdown(&mut self) {
        if let Some(mut c) = self.conn.take() {
            c.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::tests::preauthed;
    use crate::http::fake::FakeHttp;
    use crate::rta::fake::FakeRta;
    use crate::util::{test_log, FakeClock};
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::channel;
    use std::sync::Mutex;

    fn info() -> SessionInfo {
        SessionInfo {
            host_name: "\u{a7}aMy Host\u{a7}r ".into(),
            world_name: "".into(),
            players: 0,
            max_players: 0,
            game_mode: "Survival".into(),
            version: "26.20".into(),
            protocol: 2225,
        }
    }

    fn identity() -> Identity {
        Identity {
            xuid: "2535400000000001".into(),
            connection_id: "CID".into(),
            nethernet_id: 1234567890123,
            pmsg_id: "PMID-1".into(),
        }
    }

    #[test]
    fn body_matches_the_java_create_session_request_shape() {
        let mut nonces = BTreeMap::new();
        nonces.insert("42".to_string(), "00ff00ff00ff00ff".to_string());
        let body = create_session_body(&info(), &identity(), &nonces, "SUB");
        let expected = json!({
            "members": {"me": {
                "constants": {"system": {"xuid": "2535400000000001", "initialize": true}},
                "properties": {"system": {"active": true, "connection": "CID", "subscription": {"id": "SUB", "changeTypes": ["everything"]}}}
            }},
            "properties": {
                "system": {"joinRestriction": "followed", "readRestriction": "followed", "closed": false},
                "custom": {
                    "BroadcastSetting": 3, "CrossPlayDisabled": false, "Joinability": "joinable_by_friends", "LanGame": false,
                    "MaxMemberCount": 2, "MemberCount": 1, "OnlineCrossPlatformGame": true,
                    "SupportedConnections": [{"ConnectionType": 7, "HostIpAddress": "", "HostPort": 0, "NetherNetId": 1234567890123u64, "PmsgId": "PMID-1"}],
                    "TitleId": 0, "TransportLayer": 2, "levelId": "level", "hostName": "My Host", "ownerId": "2535400000000001",
                    "rakNetGUID": "", "worldName": "My Host", "worldType": "Survival", "protocol": 2225, "version": "26.20",
                    "isEditorWorld": false, "isHardcore": false, "nonces": {"42": "00ff00ff00ff00ff"}
                }
            }
        });
        assert_eq!(body, expected);
    }

    #[test]
    fn info_rules_players_min_one_max_above_players_colors_stripped() {
        let mut i = info();
        i.players = 5;
        i.max_players = 5;
        assert_eq!((i.players(), i.max_players()), (5, 6));
        i.players = 3;
        i.max_players = 20;
        assert_eq!(i.max_players(), 20);
        assert_eq!(
            strip_colors("\u{a7}l\u{a7}6Gold\u{a7}r Server "),
            "Gold Server"
        );
        i.host_name = "".into();
        assert_eq!(i.host(), "MCXboxBroadcast");
    }

    #[test]
    fn close_body_shapes() {
        assert_eq!(close_body(false)["properties"]["system"]["closed"], true);
        assert!(close_body(false)["properties"].get("custom").is_none());
        assert_eq!(
            close_body(true)["properties"]["custom"],
            json!({"BroadcastSetting": 1, "Joinability": "invite_only"})
        );
    }

    /// A tiny session directory: remembers the last PUT, returns `members` member entries.
    struct Dir {
        members: Mutex<Vec<String>>,
    }

    fn dir_http(dir: Arc<Dir>) -> Arc<FakeHttp> {
        FakeHttp::new(move |r| {
            let members = || {
                let m: serde_json::Map<String, Value> = dir
                    .members
                    .lock()
                    .unwrap()
                    .iter()
                    .enumerate()
                    .map(|(i, x)| (i.to_string(), json!({"constants": {"system": {"xuid": x}}})))
                    .collect();
                Value::Object(m)
            };
            match (r.method, r.url.as_str()) {
                ("PUT", u) if u.contains("/sessions/") => {
                    Response::new(200, &json!({"members": members()}).to_string())
                }
                ("GET", u) if u.contains("/sessions/") => {
                    Response::new(200, &json!({"members": members()}).to_string())
                }
                ("POST", HANDLES_URL) => Response::new(200, r#"{"id":"HANDLE-1"}"#),
                ("POST", u) if u.contains("userpresence") => {
                    Response::new(200, "").with_header("X-Heartbeat-After", "120")
                }
                _ => Response::new(404, ""),
            }
        })
    }

    struct Env {
        mgr: SessionManager,
        http: Arc<FakeHttp>,
        rta: Arc<FakeRta>,
        clock: Arc<FakeClock>,
        dir: Arc<Dir>,
    }

    fn env() -> Env {
        let clock = FakeClock::new(1_800_000_000);
        let dir = Arc::new(Dir {
            members: Mutex::new(vec!["2535400000000001".into()]),
        });
        let http = dir_http(dir.clone());
        let auth = preauthed(http.clone(), clock.clone());
        let rta = FakeRta::new();
        let (log, _) = test_log(clock.clone());
        let (tx, _rx) = channel();
        let mgr = SessionManager::new(auth, clock.clone(), log, rta.clone(), tx, info(), true);
        Env {
            mgr,
            http,
            rta,
            clock,
            dir,
        }
    }

    fn puts(h: &FakeHttp) -> Vec<Request> {
        h.requests()
            .into_iter()
            .filter(|r| r.method == "PUT")
            .collect()
    }

    #[test]
    fn publish_puts_session_then_creates_handle_with_rta_connection_id() {
        let mut e = env();
        e.mgr.publish().unwrap();
        let reqs = e.http.requests();
        assert_eq!(reqs[0].method, "PUT");
        assert_eq!(reqs[0].get_header("x-xbl-contract-version"), Some("107"));
        assert_eq!(reqs[0].get_header("Authorization"), Some("XBL3.0 x=U;T"));
        assert!(reqs[0].url.starts_with(&format!("https://sessiondirectory.xboxlive.com/serviceconfigs/{SCID}/sessionTemplates/MinecraftLobby/sessions/")));
        let b: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(
            b["members"]["me"]["properties"]["system"]["connection"],
            "CID-1"
        );
        assert_eq!(
            b["properties"]["custom"]["SupportedConnections"][0]["PmsgId"],
            "PMID-1"
        );
        assert!(
            b["properties"]["custom"]["SupportedConnections"][0]["NetherNetId"]
                .as_u64()
                .unwrap()
                > 0
        );
        let h: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!(
            h,
            json!({"version": 1, "type": "activity", "sessionRef": {"scid": SCID, "templateName": "MinecraftLobby", "name": e.mgr.session_id()}})
        );
        assert_eq!(e.mgr.handle_id.as_deref(), Some("HANDLE-1"));
    }

    #[test]
    fn presence_returns_heartbeat_header_or_default() {
        let mut e = env();
        assert_eq!(e.mgr.presence().unwrap(), 120);
        let r = e.http.requests().pop().unwrap();
        assert_eq!(r.get_header("x-xbl-contract-version"), Some("3"));
        assert_eq!(
            serde_json::from_slice::<Value>(&r.body).unwrap(),
            json!({"state": "active"})
        );
        assert!(r
            .url
            .ends_with("/users/xuid(2535400000000001)/devices/current/titles/current"));
    }

    #[test]
    fn dead_rta_is_reconnected_on_the_next_update_with_the_new_connection_id() {
        let mut e = env();
        e.mgr.publish().unwrap();
        e.rta.open.store(false, Ordering::SeqCst);
        e.mgr.update(info()).unwrap();
        assert_eq!(e.rta.connects.load(Ordering::SeqCst), 2);
        let last: Value = serde_json::from_slice(&puts(&e.http).pop().unwrap().body).unwrap();
        assert_eq!(
            last["members"]["me"]["properties"]["system"]["connection"],
            "CID-2"
        );
    }

    #[test]
    fn rta_failure_surfaces_as_error() {
        let mut e = env();
        e.rta.fail.store(true, Ordering::SeqCst);
        assert!(matches!(e.mgr.publish(), Err(SessionError::Other(_))));
    }

    #[test]
    fn nonces_added_for_new_members_dropped_for_stale_and_no_put_when_unchanged() {
        let mut e = env();
        e.mgr.publish().unwrap();
        *e.dir.members.lock().unwrap() =
            vec!["2535400000000001".into(), "111".into(), "222".into()];
        let before = puts(&e.http).len();
        e.mgr.update_nonces().unwrap();
        let ps = puts(&e.http);
        assert_eq!(ps.len(), before + 1);
        let b: Value = serde_json::from_slice(&ps.last().unwrap().body).unwrap();
        let n = b["properties"]["custom"]["nonces"].as_object().unwrap();
        assert_eq!(
            n.keys().collect::<Vec<_>>(),
            ["111", "222"],
            "own xuid has no nonce"
        );
        for v in n.values() {
            let s = v.as_str().unwrap();
            assert_eq!(s.len(), 16);
            assert!(s.bytes().all(|c| c.is_ascii_hexdigit()));
        }
        e.mgr.update_nonces().unwrap();
        assert_eq!(
            puts(&e.http).len(),
            before + 1,
            "unchanged members must not PUT"
        );
        *e.dir.members.lock().unwrap() = vec!["2535400000000001".into(), "111".into()];
        e.mgr.update_nonces().unwrap();
        let b: Value = serde_json::from_slice(&puts(&e.http).last().unwrap().body).unwrap();
        assert_eq!(
            b["properties"]["custom"]["nonces"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["111"]
        );
    }

    #[test]
    fn rotation_at_28_members_publishes_new_session_and_closes_old_after_grace() {
        let mut e = env();
        e.mgr.publish().unwrap();
        let old = e.mgr.session_id().to_string();
        *e.dir.members.lock().unwrap() = (0..28).map(|i| i.to_string()).collect();
        // The new session is empty again after the rotation
        e.mgr.update(info()).unwrap();
        let new = e.mgr.session_id().to_string();
        assert_ne!(old, new);
        assert!(puts(&e.http).iter().any(|p| p.url.ends_with(&new)));
        // not closed before the grace period
        e.mgr.close_due_sessions();
        assert!(!puts(&e.http).iter().any(|p| p.url.ends_with(&old)
            && serde_json::from_slice::<Value>(&p.body).unwrap()["properties"]["system"]
                ["closed"]
                == true));
        e.clock.advance(ROTATE_GRACE_SECS);
        e.mgr.close_due_sessions();
        let closing = puts(&e.http).pop().unwrap();
        assert!(closing.url.ends_with(&old));
        let b: Value = serde_json::from_slice(&closing.body).unwrap();
        assert_eq!(b["properties"]["system"]["closed"], true);
        assert_eq!(b["properties"]["custom"]["Joinability"], "invite_only");
        // handle created for the new session
        let handles: Vec<_> = e
            .http
            .requests()
            .into_iter()
            .filter(|r| r.url == HANDLES_URL)
            .collect();
        assert_eq!(handles.len(), 2);
    }

    #[test]
    fn http_error_status_becomes_session_error_with_status() {
        let clock = FakeClock::new(1_800_000_000);
        let http = FakeHttp::new(|_| Response::new(403, "nope"));
        let auth = preauthed(http, clock.clone());
        let (log, _) = test_log(clock.clone());
        let (tx, _rx) = channel();
        let mut m = SessionManager::new(auth, clock, log, FakeRta::new(), tx, info(), true);
        let e = m.publish().unwrap_err().to_string();
        assert!(e.contains("403"), "{e}");
    }
}
