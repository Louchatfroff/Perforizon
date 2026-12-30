// Copyright (C) rtm516 and MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright 2026 CloudburstMC (Network, Apache-2.0): irrld, rtm516
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only AND Apache-2.0
// Ported from MCXboxBroadcast `HttpRelaySignaling` (commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d) and
// CloudburstMC/Network `NetherNetHTTPClientSignaling` (commit 9fa29ab411571fd0b0b75ab74c7fe76ac40a8e80,
// Apache License 2.0, https://www.apache.org/licenses/LICENSE-2.0). Notice kept in README.md.
//! The join relay: offers that arrive through the Xbox signaling websocket are forwarded to the
//! target server's HTTP signaling (`POST /v1/join/<id>`, `application/sdp`) and the answer goes
//! back through the websocket. After that the client and the target talk WebRTC directly; no game
//! traffic passes through this process and it does not terminate WebRTC itself.
//!
//! One thread owns the websocket (`run_loop`). Each ready offer is relayed on a short-lived worker
//! thread because the HTTP call blocks; its result comes back over a channel.

use crate::http::{Http, Request};
use crate::nethernet::*;
use crate::signaling::{Incoming, Signaling, Timing, TransportConnector};
use crate::util::Log;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The server that terminates WebRTC (Geyser Standalone). Plain HTTP unless `https`.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetCfg {
    pub host: String,
    pub port: u16,
    pub https: bool,
}

impl TargetCfg {
    pub fn base(&self) -> String {
        let h = if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!(
            "{}://{}:{}",
            if self.https { "https" } else { "http" },
            h,
            self.port
        )
    }
    pub fn describe(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

fn reason_of(body: &[u8]) -> String {
    let t = printable(&String::from_utf8_lossy(body), 200);
    if t.is_empty() {
        t
    } else {
        format!(": {t}")
    }
}

/// `GET /v1/join?id=<id>`: does the target speak NetherNet signaling, and what does it advertise.
/// `Ok(None)` means it answered 2xx without a status document (vanilla BDS does that).
pub fn probe(
    http: &dyn Http,
    t: &TargetCfg,
    id: &str,
    timeout: Duration,
) -> Result<Option<Pong>, String> {
    let mut req =
        Request::get(format!("{}/v1/join?id={id}", t.base())).header("Accept", "application/json");
    req.timeout = timeout;
    let r = http.send(req).map_err(|e| {
        format!(
            "{} could not be reached: {}",
            t.describe(),
            printable(&e, 200)
        )
    })?;
    match r.status {
        200..=299 if r.body.iter().all(u8::is_ascii_whitespace) => Ok(None),
        200..=299 => Pong::parse(&r.text()).map(Some).map_err(|_| {
            format!(
                "{} answered the probe with something other than a NetherNet status",
                t.describe()
            )
        }),
        404 => Err(format!(
            "{} does not serve NetherNet (HTTP 404)",
            t.describe()
        )),
        426 => Err(format!(
            "{} requires TLS (HTTP 426): set target.https = true",
            t.describe()
        )),
        c => Err(format!(
            "{} answered HTTP {c} to the probe{}",
            t.describe(),
            reason_of(&r.body)
        )),
    }
}

/// `POST /v1/join/<id>` with the offer; the answer must be an SDP (a rejection may be a 2xx with a short body).
fn post_offer(
    http: &dyn Http,
    t: &TargetCfg,
    id: &str,
    sdp: &str,
    timeout: Duration,
) -> Result<String, String> {
    let mut req = Request::post(format!("{}/v1/join/{id}", t.base()))
        .header("Content-Type", "application/sdp")
        .header("Accept", "application/sdp");
    req.body = sdp.as_bytes().to_vec();
    req.timeout = timeout;
    let r = http.send(req).map_err(|e| {
        format!(
            "could not reach the signaling endpoint: {}",
            printable(&e, 200)
        )
    })?;
    if !r.ok() {
        let tls = if r.status == 426 {
            " (TLS required)"
        } else {
            ""
        };
        return Err(format!("HTTP {}{tls}{}", r.status, reason_of(&r.body)));
    }
    let answer = r.text();
    if !answer.starts_with("v=") {
        return Err(format!(
            "HTTP {} without an SDP answer{}",
            r.status,
            reason_of(&r.body)
        ));
    }
    Ok(answer)
}

/// Upstream `flush`: probe the endpoint like `NetherNetHTTPClientSignaling.connect` does (failure is
/// "session not found", code 1), then post the offer (failure is "connect request", code 6).
fn relay_offer(
    http: &dyn Http,
    p: &RelayParams,
    id: &str,
    sdp: &str,
) -> Result<String, (u32, String)> {
    probe(http, &p.target, id, p.http_timeout).map_err(|e| (ERROR_SERVER_NOT_FOUND, e))?;
    let sdp = if p.allow_ipv6 {
        sdp.to_string()
    } else {
        strip_ipv6_candidates(sdp)
    };
    post_offer(http, &p.target, id, &sdp, p.http_timeout).map_err(|e| (ERROR_CONNECT_REQUEST, e))
}

#[derive(Clone)]
pub struct RelayParams {
    /// Our NetherNet id, the one the published session carries.
    pub network_id: String,
    pub target: TargetCfg,
    pub allow_ipv6: bool,
    /// Wait this long after the last candidate before relaying (upstream 500 ms) ...
    pub quiet: Duration,
    /// ... and never longer than this after the offer (upstream 3 s).
    pub max_gather: Duration,
    pub http_timeout: Duration,
    /// How long one websocket read may block.
    pub tick: Duration,
    pub timing: Timing,
}

impl RelayParams {
    pub fn new(network_id: String, target: TargetCfg, allow_ipv6: bool) -> Self {
        RelayParams {
            network_id,
            target,
            allow_ipv6,
            quiet: Duration::from_millis(500),
            max_gather: Duration::from_secs(3),
            http_timeout: Duration::from_secs(10),
            tick: Duration::from_millis(100),
            timing: Timing::default(),
        }
    }
}

struct Pending {
    sender: String,
    sdp: String,
    candidates: Vec<String>,
    first: Instant,
    last: Instant,
}

struct Done {
    sender: String,
    id: String,
    result: Result<String, (u32, String)>,
}

/// Offers relayed at the same time; more are refused with a connect error instead of piling up threads.
const MAX_IN_FLIGHT: usize = 16;

fn run_loop(
    sig: &mut Signaling,
    http: &Arc<dyn Http>,
    p: &RelayParams,
    log: &Log,
    stop: &AtomicBool,
) -> String {
    let (tx, rx) = channel::<Done>();
    let in_flight = Arc::new(AtomicUsize::new(0));
    let mut pending: HashMap<String, Pending> = HashMap::new();
    let finish = |sig: &mut Signaling, d: Done| -> Result<(), String> {
        let m = mask(&d.sender);
        match d.result {
            Ok(answer) => {
                sig.send_signal(&d.sender, &connect_response(&d.id, &answer))?;
                log.event("join_answered", json!({"from_masked": m}));
            }
            Err((code, reason)) => {
                log.event("join_failed", json!({"from_masked": m, "reason": reason}));
                sig.send_signal(&d.sender, &connect_error(&d.id, code))?;
            }
        }
        Ok(())
    };
    loop {
        if stop.load(Ordering::SeqCst) {
            return "stopped".into();
        }
        let items = match sig.poll(p.tick) {
            Ok(i) => i,
            Err(e) => return printable(&e, 200),
        };
        for it in items {
            match it {
                Incoming::Warn(w) => {
                    log.warn(&format!("signaling service: {}", printable(&w, 200)))
                }
                Incoming::Signal { from, payload } => {
                    let Some(s) = parse_signal(&payload) else {
                        continue;
                    };
                    match s.kind.as_str() {
                        CONNECT_REQUEST => {
                            log.event("join_offer_received", json!({"from_masked": mask(&from)}));
                            let now = Instant::now();
                            // A second offer with the same id replaces the first (upstream cancels the old one)
                            pending.insert(
                                s.connection_id,
                                Pending {
                                    sender: from,
                                    sdp: s.payload,
                                    candidates: vec![],
                                    first: now,
                                    last: now,
                                },
                            );
                        }
                        CANDIDATE_ADD => match pending.get_mut(&s.connection_id) {
                            Some(o) => {
                                o.candidates.push(s.payload);
                                o.last = Instant::now();
                            }
                            None => {
                                log.debug("dropping a candidate whose offer was already relayed")
                            }
                        },
                        CONNECT_ERROR => {
                            pending.remove(&s.connection_id);
                            log.debug("client reported a connect error");
                        }
                        other => log.debug(&format!("unhandled signal {}", printable(other, 40))),
                    }
                }
            }
        }
        while let Ok(d) = rx.try_recv() {
            if let Err(e) = finish(sig, d) {
                return printable(&e, 200);
            }
        }
        let now = Instant::now();
        let due: Vec<String> = pending
            .iter()
            .filter(|(_, o)| now - o.last >= p.quiet || now - o.first >= p.max_gather)
            .map(|(k, _)| k.clone())
            .collect();
        for id in due {
            let o = pending.remove(&id).expect("listed above");
            if in_flight.load(Ordering::SeqCst) >= MAX_IN_FLIGHT {
                let d = Done {
                    sender: o.sender,
                    id,
                    result: Err((ERROR_CONNECT_REQUEST, "too many joins in flight".into())),
                };
                if let Err(e) = finish(sig, d) {
                    return printable(&e, 200);
                }
                continue;
            }
            in_flight.fetch_add(1, Ordering::SeqCst);
            let (http, p, tx, n) = (http.clone(), p.clone(), tx.clone(), in_flight.clone());
            std::thread::spawn(move || {
                let sdp = complete_sdp(&o.sdp, &o.candidates);
                let result = relay_offer(http.as_ref(), &p, &id, &sdp);
                n.fetch_sub(1, Ordering::SeqCst);
                let _ = tx.send(Done {
                    sender: o.sender,
                    id,
                    result,
                });
            });
        }
    }
}

pub struct RelayHandle {
    stop: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl RelayHandle {
    /// False once the websocket is gone or the relay was stopped.
    pub fn is_running(&self) -> bool {
        !self.done.load(Ordering::SeqCst)
    }
    /// Asks the relay to stop and waits up to `wait` for its thread to finish.
    pub fn stop(&self, wait: Duration) {
        self.stop.store(true, Ordering::SeqCst);
        let end = Instant::now() + wait;
        while self.is_running() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Connects the signaling websocket (with `auth_header`, the `MCToken ...` value) and starts relaying.
/// Returns once the socket is up and TURN credentials arrived, or with the reason it did not work.
/// Events: `signaling_connected` now, `signaling_disconnected{reason}` when it ends later.
pub fn start(
    connector: Arc<dyn TransportConnector>,
    http: Arc<dyn Http>,
    auth_header: String,
    p: RelayParams,
    log: Arc<Log>,
) -> Result<RelayHandle, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx): (Sender<Result<(), String>>, _) = channel();
    let (s2, d2) = (stop.clone(), done.clone());
    std::thread::spawn(move || {
        let connected = connector
            .connect(&auth_header)
            .and_then(|t| Signaling::connect(t, &p.network_id, p.timing));
        let mut sig = match connected {
            Ok(s) if !s2.load(Ordering::SeqCst) => s,
            Ok(mut s) => {
                s.close();
                d2.store(true, Ordering::SeqCst);
                return;
            }
            Err(e) => {
                d2.store(true, Ordering::SeqCst);
                let _ = ready_tx.send(Err(printable(&e, 200)));
                return;
            }
        };
        log.event(
            "signaling_connected",
            json!({"network_id": p.network_id, "turn_servers": sig.turn.len(), "target": p.target.describe()}),
        );
        let _ = ready_tx.send(Ok(()));
        let reason = run_loop(&mut sig, &http, &p, &log, &s2);
        sig.close();
        log.event("signaling_disconnected", json!({"reason": reason}));
        d2.store(true, Ordering::SeqCst);
    });
    // TCP connect 10 s + handshakes 10 s + TURN wait 10 s at most
    match ready_rx.recv_timeout(Duration::from_secs(45)) {
        Ok(Ok(())) => Ok(RelayHandle { stop, done }),
        Ok(Err(e)) => Err(e),
        Err(_) => {
            stop.store(true, Ordering::SeqCst);
            Err("signaling connect timed out".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::fake::FakeHttp;
    use crate::http::Response;
    use crate::signaling::fake::*;
    use crate::util::{events, test_log, FakeClock};
    use serde_json::Value;
    use std::sync::Mutex;

    const POOL: &str = r#"{"name":"Geyser","protocol":2225,"version":"1.26.10","level":"W","players":1,"maxPlayers":8,"gameType":0}"#;

    fn target() -> TargetCfg {
        TargetCfg {
            host: "127.0.0.1".into(),
            port: 19132,
            https: false,
        }
    }

    fn quick(allow_ipv6: bool) -> RelayParams {
        let mut p = RelayParams::new("4242".into(), target(), allow_ipv6);
        p.quiet = Duration::from_millis(40);
        p.max_gather = Duration::from_millis(200);
        p.tick = Duration::from_millis(5);
        p
    }

    fn wait_for(mut f: impl FnMut() -> bool) {
        for _ in 0..600 {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("condition not reached in 3 s");
    }

    fn names(buf: &Arc<Mutex<Vec<u8>>>) -> Vec<String> {
        events(buf)
            .iter()
            .map(|e| e["event"].as_str().unwrap().to_string())
            .filter(|n| n != "log")
            .collect()
    }

    /// Signals sent back to joiners: (to, payload).
    fn replies(t: &FakeTransport) -> Vec<(String, String)> {
        t.sent_method(RPC_SEND_MESSAGE)
            .iter()
            .filter_map(|m| {
                let inner: Value = serde_json::from_str(m["params"]["message"].as_str()?).ok()?;
                (inner["method"] == RPC_INNER_WEBRTC).then(|| {
                    (
                        m["params"]["toPlayerId"].as_str().unwrap().to_string(),
                        inner["params"]["message"].as_str().unwrap().to_string(),
                    )
                })
            })
            .collect()
    }

    struct Rig {
        t: FakeTransport,
        h: RelayHandle,
        http: Arc<FakeHttp>,
        buf: Arc<Mutex<Vec<u8>>>,
    }

    fn rig(allow_ipv6: bool, handler: impl FnMut(&Request) -> Response + Send + 'static) -> Rig {
        let t = FakeTransport::default();
        let http = FakeHttp::new(handler);
        let (log, buf) = test_log(FakeClock::new(1));
        let h = start(
            FakeConnector::new(t.clone()),
            http.clone(),
            "MCToken SECRET-TOKEN".into(),
            quick(allow_ipv6),
            log,
        )
        .unwrap();
        Rig { t, h, http, buf }
    }

    fn ok_target(r: &Request) -> Response {
        if r.method == "GET" {
            Response::new(200, POOL)
        } else {
            Response::new(200, "v=0\r\na=answer\r\n")
        }
    }

    const OFFER: &str = "CONNECTREQUEST 5 v=0\r\no=- 1 2 IN IP4 0.0.0.0\r\na=candidate:1 1 udp 1 10.0.0.5 4000 typ host\r\n";

    #[test]
    fn offer_is_relayed_with_candidates_and_answered_without_ipv6() {
        let r = rig(false, ok_target);
        r.t.push_signal("1234567890", OFFER);
        r.t.push_signal(
            "1234567890",
            "CANDIDATEADD 5 candidate:2 1 udp 1 fe80::1 4001 typ host",
        );
        r.t.push_signal(
            "1234567890",
            "CANDIDATEADD 5 candidate:3 1 udp 1 192.168.1.9 4002 typ host",
        );
        wait_for(|| !replies(&r.t).is_empty());
        let (to, msg) = replies(&r.t).remove(0);
        assert_eq!(to, "1234567890");
        assert_eq!(msg, "CONNECTRESPONSE 5 v=0\r\na=answer\r\n");
        let reqs = r.http.requests();
        let post = reqs.iter().find(|q| q.method == "POST").unwrap();
        assert_eq!(post.url, "http://127.0.0.1:19132/v1/join/5");
        assert_eq!(post.get_header("Content-Type"), Some("application/sdp"));
        let body = String::from_utf8(post.body.clone()).unwrap();
        assert!(
            body.contains("10.0.0.5") && body.contains("a=candidate:3 1 udp 1 192.168.1.9"),
            "{body}"
        );
        assert!(!body.contains("fe80"), "ipv6 stripped: {body}");
        assert!(reqs
            .iter()
            .any(|q| q.method == "GET" && q.url == "http://127.0.0.1:19132/v1/join?id=5"));
        r.h.stop(Duration::from_secs(2));
        let ev: Vec<Value> = events(&r.buf)
            .into_iter()
            .filter(|e| e["event"] != "log")
            .collect();
        let n: Vec<&str> = ev.iter().map(|e| e["event"].as_str().unwrap()).collect();
        assert_eq!(
            n,
            [
                "signaling_connected",
                "join_offer_received",
                "join_answered",
                "signaling_disconnected"
            ]
        );
        assert_eq!(ev[1]["from_masked"], "12***90");
        assert_eq!(ev[3]["reason"], "stopped");
        let all = String::from_utf8(r.buf.lock().unwrap().clone()).unwrap();
        assert!(
            !all.contains("SECRET-TOKEN") && !all.contains("v=0") && !all.contains("1234567890")
        );
    }

    #[test]
    fn ipv6_candidates_are_kept_when_allowed() {
        let r = rig(true, ok_target);
        r.t.push_signal(
            "77",
            &format!("{OFFER}a=candidate:2 1 udp 1 fe80::1 4001 typ host\r\n"),
        );
        wait_for(|| !replies(&r.t).is_empty());
        let reqs = r.http.requests();
        let post = reqs.iter().find(|q| q.method == "POST").unwrap();
        assert!(String::from_utf8_lossy(&post.body).contains("fe80::1"));
        r.h.stop(Duration::from_secs(2));
    }

    #[test]
    fn unreachable_target_answers_connect_error_1() {
        let r = rig(false, |_| Response::new(404, ""));
        r.t.push_signal("77", OFFER);
        wait_for(|| !replies(&r.t).is_empty());
        assert_eq!(replies(&r.t)[0].1, "CONNECTERROR 5 1");
        assert!(
            r.http.requests().iter().all(|q| q.method == "GET"),
            "no offer is posted"
        );
        wait_for(|| names(&r.buf).contains(&"join_failed".to_string()));
        let ev = events(&r.buf);
        let f = ev.iter().find(|e| e["event"] == "join_failed").unwrap();
        assert!(f["reason"]
            .as_str()
            .unwrap()
            .contains("does not serve NetherNet"));
        r.h.stop(Duration::from_secs(2));
    }

    #[test]
    fn refused_join_answers_connect_error_6_and_a_non_sdp_answer_counts_as_refusal() {
        let r = rig(false, |q| {
            if q.method == "GET" {
                Response::new(200, POOL)
            } else {
                Response::new(503, "server is full")
            }
        });
        r.t.push_signal("77", OFFER);
        wait_for(|| !replies(&r.t).is_empty());
        assert_eq!(replies(&r.t)[0].1, "CONNECTERROR 5 6");
        wait_for(|| names(&r.buf).contains(&"join_failed".to_string()));
        let f = events(&r.buf)
            .into_iter()
            .find(|e| e["event"] == "join_failed")
            .unwrap();
        assert_eq!(f["reason"], "HTTP 503: server is full");
        r.h.stop(Duration::from_secs(2));

        let r = rig(false, |q| {
            if q.method == "GET" {
                Response::new(200, POOL)
            } else {
                Response::new(200, "nope")
            }
        });
        r.t.push_signal("77", OFFER);
        wait_for(|| !replies(&r.t).is_empty());
        assert_eq!(replies(&r.t)[0].1, "CONNECTERROR 5 6");
        r.h.stop(Duration::from_secs(2));
    }

    #[test]
    fn connect_error_from_the_client_cancels_the_pending_offer() {
        let r = rig(false, ok_target);
        r.t.push_signal("77", OFFER);
        r.t.push_signal("77", "CONNECTERROR 5 0");
        std::thread::sleep(Duration::from_millis(300));
        assert!(r.http.requests().is_empty());
        assert!(replies(&r.t).is_empty());
        r.h.stop(Duration::from_secs(2));
    }

    #[test]
    fn same_id_offer_replaces_the_first_and_late_candidates_are_dropped() {
        let r = rig(false, ok_target);
        r.t.push_signal("77", OFFER);
        r.t.push_signal("77", OFFER);
        wait_for(|| !replies(&r.t).is_empty());
        r.t.push_signal(
            "77",
            "CANDIDATEADD 5 candidate:9 1 udp 1 1.1.1.1 1 typ host",
        );
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(
            r.http
                .requests()
                .iter()
                .filter(|q| q.method == "POST")
                .count(),
            1
        );
        assert_eq!(replies(&r.t).len(), 1);
        r.h.stop(Duration::from_secs(2));
    }

    #[test]
    fn socket_loss_ends_the_relay_with_a_disconnect_event() {
        let r = rig(false, ok_target);
        r.t.push_err("connection reset");
        wait_for(|| !r.h.is_running());
        let ev = events(&r.buf);
        assert_eq!(ev.last().unwrap()["event"], "signaling_disconnected");
        assert_eq!(ev.last().unwrap()["reason"], "connection reset");
    }

    #[test]
    fn connect_failure_is_returned_not_logged_as_connected() {
        let t = FakeTransport::default();
        t.turn_error.store(true, Ordering::SeqCst);
        let (log, buf) = test_log(FakeClock::new(1));
        let http = FakeHttp::new(ok_target);
        let mut p = quick(false);
        p.timing.connect_timeout = Duration::from_millis(200);
        let e = start(FakeConnector::new(t), http, "MCToken X".into(), p, log)
            .err()
            .unwrap();
        assert!(e.contains("TURN"), "{e}");
        assert!(names(&buf).is_empty());
        let down = FakeConnector::auto();
        down.fail.store(true, Ordering::SeqCst);
        let e = start(
            down,
            FakeHttp::new(ok_target),
            "x".into(),
            quick(false),
            test_log(FakeClock::new(1)).0,
        )
        .err()
        .unwrap();
        assert_eq!(e, "refused");
    }

    #[test]
    fn probe_classifies_the_target_answers() {
        let t = target();
        let h = |status: u16, body: &str| {
            let b = body.to_string();
            FakeHttp::new(move |_| Response::new(status, &b))
        };
        let ok = probe(h(200, POOL).as_ref(), &t, "1", Duration::from_secs(1))
            .unwrap()
            .unwrap();
        assert_eq!((ok.protocol, ok.version.as_str()), (2225, "1.26.10"));
        assert_eq!(
            probe(h(200, "").as_ref(), &t, "1", Duration::from_secs(1)),
            Ok(None)
        );
        let e = |status, body: &str| {
            probe(h(status, body).as_ref(), &t, "1", Duration::from_secs(1)).unwrap_err()
        };
        assert!(e(404, "").contains("does not serve NetherNet"));
        assert!(e(426, "").contains("https"));
        assert!(e(200, "<html>").contains("something other"));
        assert!(e(500, "boom").contains("HTTP 500 to the probe: boom"));
        struct Down;
        impl Http for Down {
            fn send(&self, _: Request) -> Result<crate::http::Response, String> {
                Err("connection refused".into())
            }
        }
        assert!(probe(&Down, &t, "1", Duration::from_secs(1))
            .unwrap_err()
            .contains("could not be reached"));
    }

    #[test]
    fn base_url_brackets_ipv6_and_honours_https() {
        let t = TargetCfg {
            host: "::1".into(),
            port: 1,
            https: true,
        };
        assert_eq!(t.base(), "https://[::1]:1");
        assert_eq!(target().base(), "http://127.0.0.1:19132");
    }
}
