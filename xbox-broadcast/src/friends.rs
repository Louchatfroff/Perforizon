// Copyright (C) rtm516, Pierpaolo Coletta (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! Friend management: accept requests, add/remove queue with rate-limit handling, invites, expiry.
//!
//! Ported from MCXboxBroadcast `FriendManager` and the expiry part of `SessionManager`.
//! Part of perforizon-xbox-broadcast, GPL-3.0-only.

use crate::auth::AuthManager;
use crate::http::Request;
use crate::session::{HANDLES_URL, SCID, TEMPLATE, TITLE_ID};
use crate::store::PlayerHistory;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

pub const FRIENDS_URL: &str = "https://peoplehub.xboxlive.com/users/me/people/friends";
pub const FRIEND_REQUESTS_URL: &str =
    "https://peoplehub.xboxlive.com/users/me/people/friendrequests(received)";
/// Wait before retrying a queue that still has entries but got no explicit Retry-After.
/// Upstream retries immediately, which spins on permanent errors.
pub const DEFAULT_RETRY_SECS: i64 = 30;

fn friend_url(xuid: &str) -> String {
    format!("https://social.xboxlive.com/users/me/people/friends/v2/xuid({xuid})")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub xuid: String,
    pub gamertag: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FriendEvent {
    Added(Person),
    RequestSent(Person),
    Removed(Person),
    Restricted(Person),
    ListFull(Person),
}

/// Guest accounts (split screen) have `xuid >> 52 == 1`.
pub fn is_guest(xuid: &str) -> bool {
    xuid.parse::<u64>().is_ok_and(|x| x >> 52 == 1)
}

/// Friends that have not been seen for `days`, and friends never seen (to be stamped as now).
pub fn expiry(
    friends: &[Person],
    history: &PlayerHistory,
    now: i64,
    days: u64,
) -> (Vec<Person>, Vec<Person>) {
    let limit = now - days as i64 * 86400;
    let mut expired = vec![];
    let mut unseen = vec![];
    for f in friends {
        match history.get(&f.xuid) {
            None => unseen.push(f.clone()),
            Some(t) if t < limit => expired.push(f.clone()),
            _ => {}
        }
    }
    (expired, unseen)
}

#[derive(Default)]
pub struct FriendManager {
    to_add: BTreeMap<String, String>,
    to_remove: BTreeMap<String, String>,
    cache: Vec<Person>,
    retry_at: i64,
    pub auto_friend: bool,
    pub initial_invite: bool,
}

impl FriendManager {
    pub fn new(auto_friend: bool, initial_invite: bool) -> Self {
        FriendManager {
            auto_friend,
            initial_invite,
            ..Default::default()
        }
    }

    pub fn has_work(&self) -> bool {
        !self.to_add.is_empty() || !self.to_remove.is_empty()
    }

    pub fn queue_add(&mut self, xuid: &str, gamertag: &str) {
        self.to_remove.remove(xuid);
        self.to_add.insert(xuid.to_string(), gamertag.to_string());
    }

    pub fn queue_remove(&mut self, xuid: &str, gamertag: &str) {
        self.to_add.remove(xuid);
        self.to_remove
            .insert(xuid.to_string(), gamertag.to_string());
    }

    pub fn cached(&self) -> &[Person] {
        &self.cache
    }

    pub fn list(&mut self, auth: &mut AuthManager) -> Result<Vec<Person>, String> {
        let r = auth
            .call(
                Request::get(FRIENDS_URL)
                    .header("x-xbl-contract-version", "7")
                    .header("accept-language", "en-GB"),
            )
            .map_err(|e| e.to_string())?;
        if !r.ok() {
            return Err(format!("friends list: status {}", r.status));
        }
        // An empty body is sometimes returned; treat it as no friends.
        let people = if r.body.is_empty() {
            vec![]
        } else {
            parse_people(&r.json::<Value>()?)
        };
        self.cache = people.clone();
        Ok(people)
    }

    /// Queues every pending (non-guest) friend request for acceptance. Returns how many were queued.
    pub fn accept_pending(&mut self, auth: &mut AuthManager) -> Result<usize, String> {
        if !self.auto_friend {
            return Ok(0);
        }
        let r = auth
            .call(
                Request::get(FRIEND_REQUESTS_URL)
                    .header("x-xbl-contract-version", "7")
                    .header("accept-language", "en-GB"),
            )
            .map_err(|e| e.to_string())?;
        if !r.ok() {
            return Err(format!("friend requests: status {}", r.status));
        }
        let mut n = 0;
        for p in parse_people(&r.json::<Value>().unwrap_or(Value::Null)) {
            if !is_guest(&p.xuid) && !self.to_add.contains_key(&p.xuid) {
                self.queue_add(&p.xuid, &p.gamertag);
                n += 1;
            }
        }
        Ok(n)
    }

    /// Runs the add/remove queues once (when the rate-limit wait is over).
    pub fn process(
        &mut self,
        auth: &mut AuthManager,
        now: i64,
        session_id: &str,
        history: &mut PlayerHistory,
    ) -> Vec<FriendEvent> {
        let mut events = vec![];
        if now < self.retry_at || !self.has_work() {
            return events;
        }
        let mut retry_after: Option<i64> = None;

        for (xuid, tag) in self.to_add.clone() {
            let p = Person {
                xuid: xuid.clone(),
                gamertag: tag,
            };
            let Ok(r) = auth.call(Request::put(friend_url(&xuid))) else {
                break;
            };
            match r.status {
                200 => {
                    self.to_add.remove(&xuid);
                    let is_friend = r
                        .json::<Value>()
                        .ok()
                        .and_then(|v| v["isFriend"].as_bool())
                        .unwrap_or(false);
                    if is_friend {
                        self.send_invite(auth, session_id, &xuid);
                        // Expiry counts from when they were added.
                        history.last_seen(&xuid, now);
                        if !self.cache.iter().any(|c| c.xuid == xuid) {
                            self.cache.push(p.clone());
                        }
                        events.push(FriendEvent::Added(p));
                    } else {
                        events.push(FriendEvent::RequestSent(p));
                    }
                }
                429 => {
                    retry_after = r.header("Retry-After").and_then(|h| h.trim().parse().ok());
                    break;
                }
                _ => {
                    // 1028: friend list full. 1011/1049: forbidden or privacy settings.
                    let code = r.json::<Value>().ok().and_then(|v| v["code"].as_i64());
                    match code {
                        Some(1028) => {
                            self.to_add.clear();
                            events.push(FriendEvent::ListFull(p));
                            break;
                        }
                        Some(1011) | Some(1049) => {
                            self.to_add.remove(&xuid);
                            // Decline their request so it is not retried forever.
                            let _ = auth.call(Request::delete(friend_url(&xuid)));
                            events.push(FriendEvent::Restricted(p));
                        }
                        _ => {}
                    }
                }
            }
        }

        // Removal has its own rate limit, so it runs even after a 429 on add.
        for (xuid, tag) in self.to_remove.clone() {
            let Ok(r) = auth.call(Request::delete(friend_url(&xuid))) else {
                break;
            };
            match r.status {
                200 | 204 => {
                    self.to_remove.remove(&xuid);
                    history.clear(&xuid);
                    self.cache.retain(|c| c.xuid != xuid);
                    events.push(FriendEvent::Removed(Person {
                        xuid,
                        gamertag: tag,
                    }));
                }
                429 => {
                    retry_after =
                        retry_after.or(r.header("Retry-After").and_then(|h| h.trim().parse().ok()));
                    break;
                }
                _ => {}
            }
        }

        if self.has_work() {
            self.retry_at = now + retry_after.unwrap_or(DEFAULT_RETRY_SECS).max(1);
        }
        events
    }

    pub fn send_invite(&self, auth: &mut AuthManager, session_id: &str, xuid: &str) {
        if !self.initial_invite {
            return;
        }
        let body = json!({
            "version": 1,
            "type": "invite",
            "sessionRef": {"scid": SCID, "templateName": TEMPLATE, "name": session_id},
            "invitedXuid": xuid,
            "inviteAttributes": {"titleId": TITLE_ID},
        });
        let mut req = Request::post(HANDLES_URL)
            .header("x-xbl-contract-version", "107")
            .json(&body);
        req.timeout = Duration::from_secs(15);
        let _ = auth.call(req);
    }

    /// Queues removal of friends not seen for `days`; stamps never-seen friends as seen now.
    pub fn run_expiry(
        &mut self,
        auth: &mut AuthManager,
        history: &mut PlayerHistory,
        now: i64,
        days: u64,
    ) -> Result<Vec<Person>, String> {
        let friends = self.list(auth)?;
        let (expired, unseen) = expiry(&friends, history, now, days);
        for u in unseen {
            history.last_seen(&u.xuid, now);
        }
        for e in &expired {
            self.queue_remove(&e.xuid, &e.gamertag);
        }
        Ok(expired)
    }
}

fn parse_people(v: &Value) -> Vec<Person> {
    v["people"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    Some(Person {
                        xuid: p["xuid"].as_str()?.to_string(),
                        gamertag: p["gamertag"].as_str().unwrap_or("Unknown").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::tests::preauthed;
    use crate::http::{fake::FakeHttp, Response};
    use crate::util::FakeClock;
    use std::sync::{Arc, Mutex};

    const NOW: i64 = 1_800_000_000;

    fn p(x: &str) -> Person {
        Person {
            xuid: x.into(),
            gamertag: format!("tag{x}"),
        }
    }

    #[test]
    fn guest_detection() {
        assert!(is_guest(&(1u64 << 52 | 5).to_string()));
        assert!(!is_guest("2535400000000001"));
        assert!(!is_guest("not a number"));
    }

    #[test]
    fn expiry_splits_expired_unseen_and_fresh() {
        let mut h = PlayerHistory::in_memory();
        h.last_seen("old", NOW - 16 * 86400);
        h.last_seen("fresh", NOW - 14 * 86400);
        let (expired, unseen) = expiry(&[p("old"), p("fresh"), p("new")], &h, NOW, 15);
        assert_eq!(expired, vec![p("old")]);
        assert_eq!(unseen, vec![p("new")]);
    }

    fn setup(f: impl FnMut(&Request) -> Response + Send + 'static) -> (AuthManager, Arc<FakeHttp>) {
        let http = FakeHttp::new(f);
        (preauthed(http.clone(), FakeClock::new(NOW)), http)
    }

    #[test]
    fn accept_pending_queues_non_guests_only() {
        let guest = (1u64 << 52 | 9).to_string();
        let (mut auth, http) = setup(move |_| {
            Response::new(200, &json!({"people": [{"xuid": "111", "gamertag": "A"}, {"xuid": guest, "gamertag": "G"}]}).to_string())
        });
        let mut f = FriendManager::new(true, true);
        assert_eq!(f.accept_pending(&mut auth).unwrap(), 1);
        assert!(f.has_work());
        let r = &http.requests()[0];
        assert_eq!(r.url, FRIEND_REQUESTS_URL);
        assert_eq!(r.get_header("x-xbl-contract-version"), Some("7"));
        let mut off = FriendManager::new(false, true);
        assert_eq!(off.accept_pending(&mut auth).unwrap(), 0);
        assert_eq!(
            http.requests().len(),
            1,
            "auto-friend off must not call the API"
        );
    }

    #[test]
    fn add_success_invites_and_stamps_history() {
        let (mut auth, http) = setup(|r| {
            if r.method == "PUT" {
                Response::new(200, r#"{"isFriend":true}"#)
            } else {
                Response::new(200, "{}")
            }
        });
        let mut f = FriendManager::new(true, true);
        f.queue_add("111", "A");
        let mut h = PlayerHistory::in_memory();
        let ev = f.process(&mut auth, NOW, "SESS", &mut h);
        assert_eq!(
            ev,
            vec![FriendEvent::Added(Person {
                xuid: "111".into(),
                gamertag: "A".into()
            })]
        );
        assert_eq!(h.get("111"), Some(NOW));
        assert!(!f.has_work());
        let reqs = http.requests();
        let inv = reqs.iter().find(|r| r.url == HANDLES_URL).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&inv.body).unwrap(),
            json!({"version": 1, "type": "invite", "sessionRef": {"scid": SCID, "templateName": "MinecraftLobby", "name": "SESS"}, "invitedXuid": "111", "inviteAttributes": {"titleId": "896928775"}})
        );
        assert!(reqs[0]
            .url
            .ends_with("/users/me/people/friends/v2/xuid(111)"));
    }

    #[test]
    fn invite_disabled_and_not_yet_friend_cases() {
        let (mut auth, http) = setup(|_| Response::new(200, r#"{"isFriend":false}"#));
        let mut f = FriendManager::new(true, false);
        f.queue_add("111", "A");
        let ev = f.process(&mut auth, NOW, "S", &mut PlayerHistory::in_memory());
        assert!(matches!(ev[0], FriendEvent::RequestSent(_)));
        assert_eq!(http.requests().len(), 1);
    }

    #[test]
    fn rate_limit_waits_for_retry_after_then_retries() {
        let n = Arc::new(Mutex::new(0));
        let n2 = n.clone();
        let (mut auth, http) = setup(move |_| {
            let mut c = n2.lock().unwrap();
            *c += 1;
            if *c == 1 {
                Response::new(429, "").with_header("Retry-After", "45")
            } else {
                Response::new(200, r#"{"isFriend":true}"#)
            }
        });
        let mut f = FriendManager::new(true, false);
        f.queue_add("1", "A");
        f.queue_add("2", "B");
        let mut h = PlayerHistory::in_memory();
        assert!(f.process(&mut auth, NOW, "S", &mut h).is_empty());
        assert_eq!(http.requests().len(), 1, "stops at the first 429");
        assert!(f.process(&mut auth, NOW + 44, "S", &mut h).is_empty());
        assert_eq!(http.requests().len(), 1, "still waiting");
        let ev = f.process(&mut auth, NOW + 45, "S", &mut h);
        assert_eq!(ev.len(), 2);
        assert!(!f.has_work());
    }

    #[test]
    fn error_codes_list_full_and_restricted() {
        let (mut auth, http) = setup(|r| {
            if r.method == "DELETE" {
                return Response::new(200, "");
            }
            if r.url.contains("xuid(1)") {
                Response::new(400, r#"{"code":1049}"#)
            } else {
                Response::new(400, r#"{"code":1028}"#)
            }
        });
        let mut f = FriendManager::new(true, false);
        f.queue_add("1", "A");
        f.queue_add("2", "B");
        f.queue_add("3", "C");
        let ev = f.process(&mut auth, NOW, "S", &mut PlayerHistory::in_memory());
        assert!(matches!(ev[0], FriendEvent::Restricted(_)));
        assert!(matches!(ev[1], FriendEvent::ListFull(_)));
        assert!(!f.has_work(), "list full clears the queue");
        assert!(
            http.requests()
                .iter()
                .any(|r| r.method == "DELETE" && r.url.contains("xuid(1)")),
            "restricted request is declined"
        );
    }

    #[test]
    fn unknown_error_keeps_entry_and_backs_off_instead_of_spinning() {
        let (mut auth, http) = setup(|_| Response::new(500, ""));
        let mut f = FriendManager::new(true, false);
        f.queue_add("1", "A");
        let mut h = PlayerHistory::in_memory();
        f.process(&mut auth, NOW, "S", &mut h);
        f.process(&mut auth, NOW + 1, "S", &mut h);
        assert_eq!(http.requests().len(), 1);
        f.process(&mut auth, NOW + DEFAULT_RETRY_SECS, "S", &mut h);
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn expiry_run_queues_removals_and_remove_clears_history() {
        let (mut auth, http) = setup(|r| {
            if r.method == "GET" {
                Response::new(200, &json!({"people": [{"xuid": "old", "gamertag": "O"}, {"xuid": "new", "gamertag": "N"}]}).to_string())
            } else {
                Response::new(204, "")
            }
        });
        let mut h = PlayerHistory::in_memory();
        h.last_seen("old", NOW - 20 * 86400);
        let mut f = FriendManager::new(true, false);
        let expired = f.run_expiry(&mut auth, &mut h, NOW, 15).unwrap();
        assert_eq!(expired.len(), 1);
        assert_eq!(
            h.get("new"),
            Some(NOW),
            "never-seen friends start counting now"
        );
        let ev = f.process(&mut auth, NOW, "S", &mut h);
        assert!(matches!(&ev[0], FriendEvent::Removed(x) if x.xuid == "old"));
        assert_eq!(h.get("old"), None);
        assert!(http.requests().iter().any(|r| r.method == "DELETE"));
    }

    #[test]
    fn empty_friends_body_is_no_friends() {
        let (mut auth, _) = setup(|_| Response::new(200, ""));
        assert!(FriendManager::new(true, true)
            .list(&mut auth)
            .unwrap()
            .is_empty());
    }
}
