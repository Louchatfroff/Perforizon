// Copyright (C) rtm516 and MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright 2026 CloudburstMC (Network, Apache-2.0): irrld, rtm516, Kas-tle, Joshua Castle
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only AND Apache-2.0
// Ported from CloudburstMC/Network branch nethernet, commit 9fa29ab411571fd0b0b75ab74c7fe76ac40a8e80
// (NetherNetXboxRpcSignaling, AbstractNetherNetXboxSignaling), Apache License 2.0
// (https://www.apache.org/licenses/LICENSE-2.0). Notice kept in README.md. Combined work: GPL-3.0-only.
//! Client of the Minecraft signaling websocket (JSON-RPC 2.0 over text frames).
//!
//! `Transport` is one connected websocket as text frames; `Signaling` speaks the protocol on top of it:
//! TURN credentials at connect, `System_Ping_v1_0` keepalive (first after 30 s, then every 50 s),
//! delivery notifications for every received message, and `Signaling_WebRtc_v1_0` signals in and out.
//! Everything is synchronous and driven by `poll`, so one thread owns the socket.

use crate::nethernet::*;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub trait Transport: Send {
    /// The next text frame; `Ok(None)` when nothing arrived within `wait`; `Err` when the socket is gone.
    fn recv(&mut self, wait: Duration) -> Result<Option<String>, String>;
    fn send(&mut self, text: &str) -> Result<(), String>;
    fn close(&mut self);
}

pub trait TransportConnector: Send + Sync {
    /// Opens the websocket with the `MCToken ...` Authorization header.
    fn connect(&self, auth_header: &str) -> Result<Box<dyn Transport>, String>;
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub ping_initial: Duration,
    pub ping_period: Duration,
    pub connect_timeout: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            ping_initial: Duration::from_secs(30),
            ping_period: Duration::from_secs(50),
            connect_timeout: Duration::from_secs(10),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// A WebRTC signal `<type> <connection id> <payload>` sent to us by `from` (a NetherNet id).
    Signal { from: String, payload: String },
    /// The service says we are not registered or our identity expired. Upstream only notes it.
    Warn(String),
}

pub struct Signaling {
    t: Box<dyn Transport>,
    local_id: String,
    next_ping: Instant,
    ping_period: Duration,
    turn_id: Option<String>,
    turn_result: Option<Result<Vec<TurnServer>, String>>,
    queue: VecDeque<Incoming>,
    pub turn: Vec<TurnServer>,
}

fn id_text(v: &Value) -> String {
    v.as_str()
        .map(String::from)
        .unwrap_or_else(|| v.to_string())
}

impl Signaling {
    /// Requests TURN credentials and waits for the answer; that is what makes the socket usable.
    pub fn connect(
        t: Box<dyn Transport>,
        local_id: &str,
        timing: Timing,
    ) -> Result<Signaling, String> {
        let mut s = Signaling {
            t,
            local_id: local_id.to_string(),
            next_ping: Instant::now() + timing.ping_initial,
            ping_period: timing.ping_period,
            turn_id: None,
            turn_result: None,
            queue: VecDeque::new(),
            turn: vec![],
        };
        let deadline = Instant::now() + timing.connect_timeout;
        s.turn_id = Some(s.request(RPC_TURN_AUTH, json!({}))?);
        loop {
            if let Some(r) = s.turn_result.take() {
                s.turn = r.map_err(|e| format!("TURN credentials: {}", printable(&e, 200)))?;
                return Ok(s);
            }
            if Instant::now() > deadline {
                return Err("no TURN credentials within the connect timeout".into());
            }
            if let Some(f) = s.t.recv(Duration::from_millis(100))? {
                s.handle_frame(&f)?;
            }
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Result<String, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let m = json!({"params": params, "jsonrpc": "2.0", "method": method, "id": id});
        self.t.send(&m.to_string())?;
        Ok(id)
    }

    fn reply(&mut self, id: &Value) -> Result<(), String> {
        self.t
            .send(&json!({"id": id, "result": null, "jsonrpc": "2.0"}).to_string())
    }

    fn send_to(&mut self, to: &str, inner: Value) -> Result<(), String> {
        self.request(
            RPC_SEND_MESSAGE,
            json!({"toPlayerId": to, "messageId": uuid::Uuid::new_v4().to_string(), "message": inner.to_string()}),
        )
        .map(|_| ())
    }

    /// Sends a signal (for example `CONNECTRESPONSE <id> <sdp>`) to the NetherNet id `to`.
    pub fn send_signal(&mut self, to: &str, data: &str) -> Result<(), String> {
        self.send_to(
            to,
            json!({"params": {"netherNetId": self.local_id, "message": data}, "jsonrpc": "2.0", "method": RPC_INNER_WEBRTC}),
        )
    }

    /// Sends the keepalive when due, reads at most one frame (waiting up to `wait`) and returns
    /// what arrived. `Err` means the socket is gone.
    pub fn poll(&mut self, wait: Duration) -> Result<Vec<Incoming>, String> {
        if Instant::now() >= self.next_ping {
            self.request(RPC_PING, json!({}))?;
            self.next_ping = Instant::now() + self.ping_period;
        }
        if self.queue.is_empty() {
            if let Some(f) = self.t.recv(wait)? {
                self.handle_frame(&f)?;
            }
        }
        Ok(self.queue.drain(..).collect())
    }

    pub fn close(&mut self) {
        self.t.close();
    }

    fn handle_frame(&mut self, text: &str) -> Result<(), String> {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return Ok(());
        };
        if v.get("result").is_some() || (v.get("error").is_some() && v.get("id").is_some()) {
            self.handle_response(&v);
        } else if v.get("method").is_some() {
            self.handle_request(&v)?;
        }
        Ok(())
    }

    fn handle_response(&mut self, v: &Value) {
        let Some(id) = v.get("id").filter(|i| !i.is_null()).map(id_text) else {
            return;
        };
        let is_turn = self.turn_id.as_deref() == Some(id.as_str());
        match v.get("error").filter(|e| !e.is_null()) {
            Some(e) => {
                let msg = e
                    .get("message")
                    .and_then(Value::as_str)
                    .map(String::from)
                    .unwrap_or_else(|| e.to_string());
                if msg.contains("Player not registered")
                    || e["data"]["Code"].as_str() == Some("MissingOrExpiredIdentity")
                {
                    self.queue.push_back(Incoming::Warn(msg.clone()));
                }
                if is_turn {
                    self.turn_result = Some(Err(msg));
                }
            }
            None if is_turn => {
                let r = v
                    .get("result")
                    .filter(|r| !r.is_null())
                    .cloned()
                    .unwrap_or(json!({}));
                self.turn_result = Some(Ok(parse_turn_servers(&r)));
            }
            None => {}
        }
    }

    fn handle_request(&mut self, v: &Value) -> Result<(), String> {
        let id = v.get("id").filter(|i| !i.is_null());
        match v["method"].as_str().unwrap_or("") {
            RPC_RECEIVE_MESSAGE => {
                if let Some(id) = id {
                    self.reply(id)?;
                }
                // One message, or a batch of them
                match v.get("params") {
                    Some(Value::Array(a)) => {
                        for m in a {
                            self.incoming(m)?;
                        }
                    }
                    Some(m @ Value::Object(_)) => self.incoming(m)?,
                    _ => {}
                }
            }
            RPC_PING | RPC_PONG => {
                if let Some(id) = id {
                    self.reply(id)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Acknowledges one received message and queues the WebRTC signal inside it.
    fn incoming(&mut self, m: &Value) -> Result<(), String> {
        let (Some(from), Some(raw)) = (m["From"].as_str(), m["Message"].as_str()) else {
            return Ok(());
        };
        let msg_id = m["Id"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        self.send_to(
            from,
            json!({"params": {"messageId": msg_id}, "jsonrpc": "2.0", "method": RPC_INNER_DELIVERY}),
        )?;
        if let Ok(inner) = serde_json::from_str::<Value>(raw) {
            if inner["method"] == RPC_INNER_WEBRTC {
                if let Some(p) = inner["params"]["message"].as_str() {
                    self.queue.push_back(Incoming::Signal {
                        from: from.to_string(),
                        payload: p.to_string(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// The real websocket to `wss://signal.franchise.minecraft-services.net`.
pub struct WsConnector;

struct WsTransport(
    tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>,
);

impl WsTransport {
    fn set_timeout(&mut self, d: Duration) -> Result<(), String> {
        use tungstenite::stream::MaybeTlsStream;
        let t = Some(d.max(Duration::from_millis(1)));
        match self.0.get_mut() {
            MaybeTlsStream::NativeTls(s) => s.get_ref().set_read_timeout(t),
            MaybeTlsStream::Plain(s) => s.set_read_timeout(t),
            _ => Ok(()),
        }
        .map_err(|e| e.to_string())
    }
}

impl Transport for WsTransport {
    fn recv(&mut self, wait: Duration) -> Result<Option<String>, String> {
        use tungstenite::{Error, Message};
        self.set_timeout(wait)?;
        match self.0.read() {
            Ok(Message::Text(t)) => Ok(Some(t.as_str().to_string())),
            Ok(Message::Close(_)) => Err("closed by the server".into()),
            Ok(_) => {
                let _ = self.0.flush(); // queued pong
                Ok(None)
            }
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(Error::ConnectionClosed | Error::AlreadyClosed) => Err("connection closed".into()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn send(&mut self, text: &str) -> Result<(), String> {
        self.0
            .send(tungstenite::Message::text(text))
            .map_err(|e| e.to_string())
    }
    fn close(&mut self) {
        let _ = self.0.close(None);
        let _ = self.0.flush();
    }
}

impl TransportConnector for WsConnector {
    fn connect(&self, auth_header: &str) -> Result<Box<dyn Transport>, String> {
        use std::net::ToSocketAddrs;
        use tungstenite::client::IntoClientRequest;
        let mut req = SIGNALING_URL
            .into_client_request()
            .map_err(|e| e.to_string())?;
        let h = req.headers_mut();
        let hv = |s: &str| s.parse().map_err(|_| "bad header value".to_string());
        h.insert("Authorization", hv(auth_header)?);
        h.insert("User-Agent", hv(SIGNALING_USER_AGENT)?);
        h.insert("session-id", hv(&uuid::Uuid::new_v4().to_string())?);
        h.insert("request-id", hv(&uuid::Uuid::new_v4().to_string())?);
        let addr = ("signal.franchise.minecraft-services.net", 443)
            .to_socket_addrs()
            .map_err(|e| format!("resolve: {e}"))?
            .next()
            .ok_or("signaling host did not resolve")?;
        let tcp = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(10))
            .map_err(|e| format!("tcp connect: {e}"))?;
        // Bounds the TLS and websocket handshakes; recv() sets its own timeout afterwards.
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));
        // Signals are small (an SDP is a few KB); upstream aggregates at most 16 KB.
        let cfg = tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(1 << 20))
            .max_frame_size(Some(1 << 20));
        let (ws, _) = tungstenite::client_tls_with_config(req, tcp, Some(cfg), None)
            .map_err(|e| format!("signaling connect: {e}"))?;
        Ok(Box::new(WsTransport(ws)))
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// A scripted socket: frames pushed into `inbound` are read in order, everything sent is
    /// recorded, and a TURN request is answered at once (or with an error when `turn_error` is set).
    #[derive(Clone, Default)]
    pub struct FakeTransport {
        pub inbound: Arc<Mutex<VecDeque<Result<String, String>>>>,
        pub sent: Arc<Mutex<Vec<Value>>>,
        pub closed: Arc<AtomicBool>,
        pub turn_error: Arc<AtomicBool>,
        pub silent: Arc<AtomicBool>,
    }

    impl FakeTransport {
        pub fn push(&self, v: Value) {
            self.inbound.lock().unwrap().push_back(Ok(v.to_string()));
        }
        pub fn push_err(&self, e: &str) {
            self.inbound.lock().unwrap().push_back(Err(e.into()));
        }
        pub fn sent(&self) -> Vec<Value> {
            self.sent.lock().unwrap().clone()
        }
        /// Frames sent with `method`.
        pub fn sent_method(&self, m: &str) -> Vec<Value> {
            self.sent()
                .into_iter()
                .filter(|v| v["method"] == m)
                .collect()
        }
        /// An incoming `Signaling_ReceiveMessage_v1_0` carrying the WebRTC signal `payload` from `from`.
        pub fn push_signal(&self, from: &str, payload: &str) {
            let inner = json!({"params": {"netherNetId": from, "message": payload}, "jsonrpc": "2.0", "method": RPC_INNER_WEBRTC});
            self.push(
                json!({"method": RPC_RECEIVE_MESSAGE, "jsonrpc": "2.0", "id": "r1",
                "params": [{"From": from, "Message": inner.to_string(), "Id": "m1"}]}),
            );
        }
    }

    impl Transport for FakeTransport {
        fn recv(&mut self, wait: Duration) -> Result<Option<String>, String> {
            if self.closed.load(Ordering::SeqCst) {
                return Err("closed".into());
            }
            match self.inbound.lock().unwrap().pop_front() {
                Some(Ok(s)) => return Ok(Some(s)),
                Some(Err(e)) => return Err(e),
                None => {}
            }
            std::thread::sleep(wait.min(Duration::from_millis(5)));
            Ok(None)
        }
        fn send(&mut self, text: &str) -> Result<(), String> {
            if self.closed.load(Ordering::SeqCst) {
                return Err("closed".into());
            }
            let v: Value = serde_json::from_str(text).unwrap();
            if v["method"] == RPC_TURN_AUTH && !self.silent.load(Ordering::SeqCst) {
                let reply = if self.turn_error.load(Ordering::SeqCst) {
                    json!({"id": v["id"], "error": {"message": "denied"}, "jsonrpc": "2.0"})
                } else {
                    json!({"id": v["id"], "jsonrpc": "2.0", "result": {"TurnAuthServers":
                        [{"Username": "u", "Password": "p", "Urls": ["turn:t:3478"]}]}})
                };
                self.inbound
                    .lock()
                    .unwrap()
                    .push_back(Ok(reply.to_string()));
            }
            self.sent.lock().unwrap().push(v);
            Ok(())
        }
        fn close(&mut self) {
            self.closed.store(true, Ordering::SeqCst);
        }
    }

    /// Hands out the scripted socket first, then fresh ones; every socket made is kept in `made`.
    #[derive(Default)]
    pub struct FakeConnector {
        first: Mutex<Option<FakeTransport>>,
        pub made: Mutex<Vec<FakeTransport>>,
        pub fail: AtomicBool,
    }

    impl FakeConnector {
        pub fn new(t: FakeTransport) -> Arc<FakeConnector> {
            Arc::new(FakeConnector {
                first: Mutex::new(Some(t)),
                ..Default::default()
            })
        }
        pub fn auto() -> Arc<FakeConnector> {
            Arc::new(FakeConnector::default())
        }
    }

    impl TransportConnector for FakeConnector {
        fn connect(&self, _auth: &str) -> Result<Box<dyn Transport>, String> {
            if self.fail.load(Ordering::SeqCst) {
                return Err("refused".into());
            }
            let t = self.first.lock().unwrap().take().unwrap_or_default();
            self.made.lock().unwrap().push(t.clone());
            Ok(Box::new(t))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    fn quick() -> Timing {
        Timing {
            ping_initial: Duration::from_millis(30),
            ping_period: Duration::from_millis(30),
            connect_timeout: Duration::from_millis(300),
        }
    }

    #[test]
    fn connect_requests_turn_credentials_and_keeps_them() {
        let t = FakeTransport::default();
        let s = Signaling::connect(Box::new(t.clone()), "42", quick()).unwrap();
        assert_eq!(s.turn.len(), 1);
        let req = &t.sent_method(RPC_TURN_AUTH)[0];
        assert_eq!(req["jsonrpc"], "2.0");
        assert!(req["id"].is_string());
    }

    #[test]
    fn connect_fails_on_turn_error_and_on_silence() {
        let t = FakeTransport::default();
        t.turn_error
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let e = Signaling::connect(Box::new(t), "42", quick())
            .err()
            .unwrap();
        assert!(e.contains("denied"), "{e}");
        let t = FakeTransport::default();
        t.silent.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(Signaling::connect(Box::new(t), "42", quick()).is_err());
    }

    #[test]
    fn received_message_is_acknowledged_twice_and_its_signal_returned() {
        let t = FakeTransport::default();
        let mut s = Signaling::connect(Box::new(t.clone()), "42", quick()).unwrap();
        t.push_signal("777", "CONNECTREQUEST 5 v=0");
        let got = s.poll(Duration::from_millis(10)).unwrap();
        assert_eq!(
            got,
            vec![Incoming::Signal {
                from: "777".into(),
                payload: "CONNECTREQUEST 5 v=0".into()
            }]
        );
        // result for the request id r1
        assert!(t
            .sent()
            .iter()
            .any(|v| v["id"] == "r1" && v["result"].is_null() && v.get("result").is_some()));
        // delivery notification to the sender, carrying the message id
        let d = &t.sent_method(RPC_SEND_MESSAGE)[0];
        assert_eq!(d["params"]["toPlayerId"], "777");
        let inner: Value = serde_json::from_str(d["params"]["message"].as_str().unwrap()).unwrap();
        assert_eq!(inner["method"], RPC_INNER_DELIVERY);
        assert_eq!(inner["params"]["messageId"], "m1");
    }

    #[test]
    fn single_object_params_and_non_webrtc_inner_messages() {
        let t = FakeTransport::default();
        let mut s = Signaling::connect(Box::new(t.clone()), "42", quick()).unwrap();
        t.push(
            json!({"method": RPC_RECEIVE_MESSAGE, "id": 9, "jsonrpc": "2.0",
            "params": {"From": "8", "Message": "{\"method\":\"other\"}"}}),
        );
        assert!(s.poll(Duration::from_millis(10)).unwrap().is_empty());
        assert_eq!(
            t.sent_method(RPC_SEND_MESSAGE).len(),
            1,
            "still acknowledged"
        );
        assert!(t.sent().iter().any(|v| v["id"] == 9));
    }

    #[test]
    fn send_signal_uses_the_webrtc_envelope_with_our_network_id() {
        let t = FakeTransport::default();
        let mut s = Signaling::connect(Box::new(t.clone()), "42", quick()).unwrap();
        s.send_signal("777", "CONNECTERROR 5 6").unwrap();
        let m = &t.sent_method(RPC_SEND_MESSAGE)[0];
        assert_eq!(m["params"]["toPlayerId"], "777");
        let inner: Value = serde_json::from_str(m["params"]["message"].as_str().unwrap()).unwrap();
        assert_eq!(inner["method"], RPC_INNER_WEBRTC);
        assert_eq!(inner["params"]["netherNetId"], "42");
        assert_eq!(inner["params"]["message"], "CONNECTERROR 5 6");
    }

    #[test]
    fn keepalive_ping_is_sent_and_server_pings_are_answered() {
        let t = FakeTransport::default();
        let mut s = Signaling::connect(Box::new(t.clone()), "42", quick()).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        s.poll(Duration::from_millis(1)).unwrap();
        assert_eq!(t.sent_method(RPC_PING).len(), 1);
        t.push(json!({"method": RPC_PING, "id": "p1", "jsonrpc": "2.0"}));
        s.poll(Duration::from_millis(1)).unwrap();
        assert!(t
            .sent()
            .iter()
            .any(|v| v["id"] == "p1" && v["result"].is_null()));
    }

    #[test]
    fn not_registered_errors_become_warnings_and_closed_sockets_errors() {
        let t = FakeTransport::default();
        let mut s = Signaling::connect(Box::new(t.clone()), "42", quick()).unwrap();
        t.push(json!({"id": "x", "error": {"message": "Player not registered"}}));
        assert_eq!(
            s.poll(Duration::from_millis(1)).unwrap(),
            vec![Incoming::Warn("Player not registered".into())]
        );
        t.push(json!({"id": "y", "error": {"message": "m", "data": {"Code": "MissingOrExpiredIdentity"}}}));
        assert_eq!(s.poll(Duration::from_millis(1)).unwrap().len(), 1);
        t.push_err("connection reset");
        assert_eq!(
            s.poll(Duration::from_millis(1)).unwrap_err(),
            "connection reset"
        );
    }
}
