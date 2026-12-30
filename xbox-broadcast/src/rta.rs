// Copyright (C) rtm516, Tim203, Marc Simon, Kas-tle, Daniel Norris (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! Xbox Real-Time Activity websocket (wss://rta.xboxlive.com/connect).
//!
//! Ported from MCXboxBroadcast `RtaWebsocketClient`. Part of perforizon-xbox-broadcast, GPL-3.0-only.
//! The connection id it hands out goes into the session member; friend request and session
//! change notifications are forwarded to the main loop through a channel.

use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tungstenite::{client::IntoClientRequest, stream::MaybeTlsStream, Message};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq)]
pub enum RtaEvent {
    /// `IncomingFriendRequestCountChanged`
    FriendRequests,
    /// An event carrying `ncid`: somebody joined or left, nonces must be synced.
    SessionChanged,
    /// The socket is gone.
    Closed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RtaMsg {
    ConnectionId(String),
    Event(RtaEvent),
}

/// Parses one text frame. Frames are `[type, seq, ...]`: 1 subscribe reply, 3 event.
pub fn parse_message(text: &str) -> Vec<RtaMsg> {
    let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    let mut out = vec![];
    match parts.first().and_then(Value::as_u64) {
        Some(1) => {
            if let Some(id) = parts.get(4).and_then(|d| d["ConnectionId"].as_str()) {
                out.push(RtaMsg::ConnectionId(id.to_string()));
            }
        }
        Some(3) => {
            if let Some(data) = parts.get(2) {
                if data["NotificationType"] == "IncomingFriendRequestCountChanged" {
                    out.push(RtaMsg::Event(RtaEvent::FriendRequests));
                }
                if data.get("ncid").is_some() {
                    out.push(RtaMsg::Event(RtaEvent::SessionChanged));
                }
            }
        }
        _ => {}
    }
    out
}

pub trait RtaConn: Send {
    fn connection_id(&self) -> String;
    fn is_open(&self) -> bool;
    fn close(&mut self);
}

pub trait RtaConnector: Send + Sync {
    /// Connects, waits for the connection id (10 s) and subscribes to friend updates.
    fn connect(
        &self,
        auth_header: &str,
        xuid: &str,
        events: Sender<RtaEvent>,
    ) -> Result<Box<dyn RtaConn>, String>;
}

pub struct WsRta;

struct WsConn {
    id: String,
    open: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl RtaConn for WsConn {
    fn connection_id(&self) -> String {
        self.id.clone()
    }
    fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }
    fn close(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for WsConn {
    fn drop(&mut self) {
        self.close();
    }
}

impl RtaConnector for WsRta {
    fn connect(
        &self,
        auth_header: &str,
        xuid: &str,
        events: Sender<RtaEvent>,
    ) -> Result<Box<dyn RtaConn>, String> {
        let mut req = "wss://rta.xboxlive.com/connect"
            .into_client_request()
            .map_err(|e| e.to_string())?;
        req.headers_mut().insert(
            "Authorization",
            auth_header
                .parse()
                .map_err(|_| "bad auth header".to_string())?,
        );
        let (mut ws, _) = tungstenite::connect(req).map_err(|e| format!("rta connect: {e}"))?;
        let tick = Some(Duration::from_secs(1));
        match ws.get_mut() {
            MaybeTlsStream::NativeTls(s) => s
                .get_ref()
                .set_read_timeout(tick)
                .map_err(|e| e.to_string())?,
            MaybeTlsStream::Plain(s) => s.set_read_timeout(tick).map_err(|e| e.to_string())?,
            _ => {}
        }
        let open = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx_id, rx_id) = channel::<String>();
        let (o, s, x) = (open.clone(), stop.clone(), xuid.to_string());
        std::thread::spawn(move || {
            let _ = ws.send(Message::text(
                "[1,1,\"https://sessiondirectory.xboxlive.com/connections/\"]",
            ));
            let mut first = true;
            let mut last_ping = Instant::now();
            loop {
                if s.load(Ordering::SeqCst) {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    break;
                }
                match ws.read() {
                    Ok(Message::Text(t)) => {
                        for m in parse_message(t.as_str()) {
                            match m {
                                RtaMsg::ConnectionId(id) if first => {
                                    first = false;
                                    // Ask Xbox for friend updates
                                    let _ = ws.send(Message::text(format!("[1,2,\"https://social.xboxlive.com/users/xuid({x})/friends\"]")));
                                    let _ = tx_id.send(id);
                                }
                                RtaMsg::ConnectionId(_) => {}
                                RtaMsg::Event(e) => {
                                    let _ = events.send(e);
                                }
                            }
                        }
                    }
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(e))
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => break,
                }
                // Keepalive so a silently dropped connection is noticed by the failing write.
                if last_ping.elapsed() > Duration::from_secs(60) {
                    if ws.send(Message::Ping(Default::default())).is_err() {
                        break;
                    }
                    last_ping = Instant::now();
                }
            }
            o.store(false, Ordering::SeqCst);
            let _ = events.send(RtaEvent::Closed);
        });
        match rx_id.recv_timeout(CONNECT_TIMEOUT) {
            Ok(id) => Ok(Box::new(WsConn { id, open, stop })),
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                Err("RTA websocket did not return a connection id".into())
            }
        }
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    pub struct FakeRta {
        pub connects: AtomicUsize,
        pub open: Arc<AtomicBool>,
        pub fail: AtomicBool,
    }

    impl FakeRta {
        pub fn new() -> Arc<FakeRta> {
            Arc::new(FakeRta {
                connects: AtomicUsize::new(0),
                open: Arc::new(AtomicBool::new(true)),
                fail: AtomicBool::new(false),
            })
        }
    }

    struct FakeConn(String, Arc<AtomicBool>);
    impl RtaConn for FakeConn {
        fn connection_id(&self) -> String {
            self.0.clone()
        }
        fn is_open(&self) -> bool {
            self.1.load(Ordering::SeqCst)
        }
        fn close(&mut self) {
            self.1.store(false, Ordering::SeqCst);
        }
    }

    impl RtaConnector for FakeRta {
        fn connect(
            &self,
            _: &str,
            _: &str,
            _: Sender<RtaEvent>,
        ) -> Result<Box<dyn RtaConn>, String> {
            if self.fail.load(Ordering::SeqCst) {
                return Err("down".into());
            }
            let n = self.connects.fetch_add(1, Ordering::SeqCst) + 1;
            self.open.store(true, Ordering::SeqCst);
            Ok(Box::new(FakeConn(format!("CID-{n}"), self.open.clone())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_subscribe_reply_with_connection_id() {
        let m = parse_message(r#"[1,1,0,12,{"ConnectionId":"abc-123"}]"#);
        assert_eq!(m, vec![RtaMsg::ConnectionId("abc-123".into())]);
    }

    #[test]
    fn parses_friend_request_and_ncid_events() {
        assert_eq!(
            parse_message(
                r#"[3,2,{"NotificationType":"IncomingFriendRequestCountChanged","Count":1}]"#
            ),
            vec![RtaMsg::Event(RtaEvent::FriendRequests)]
        );
        assert_eq!(
            parse_message(r#"[3,5,{"ncid":"x","shoulderTaps":[]}]"#),
            vec![RtaMsg::Event(RtaEvent::SessionChanged)]
        );
    }

    #[test]
    fn ignores_everything_else() {
        assert!(parse_message("not json").is_empty());
        assert!(parse_message(r#"[2,1,0]"#).is_empty());
        assert!(parse_message(r#"[4,1]"#).is_empty());
        assert!(parse_message(r#"[3,1,{"other":1}]"#).is_empty());
    }
}
