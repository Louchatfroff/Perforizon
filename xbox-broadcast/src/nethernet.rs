// Copyright (C) rtm516 and MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright 2026 CloudburstMC (Network, Apache-2.0): irrld, rtm516, Kas-tle, Joshua Castle, SendableMetatype
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only AND Apache-2.0
// Ported from CloudburstMC/Network branch nethernet, commit 9fa29ab411571fd0b0b75ab74c7fe76ac40a8e80
// (NetherNetConstants, NetherNetXboxRpcSignaling, IceServerInfo, PongData, NetherNetHTTPClientSignaling),
// which is licensed under the Apache License 2.0 (https://www.apache.org/licenses/LICENSE-2.0).
// The Apache-2.0 notice is kept here and in README.md. The combined work is GPL-3.0-only.
//! NetherNet wire constants and pure helpers: signal framing, SDP candidate handling,
//! TURN server parsing and the `GET /v1/join` status document.

use serde_json::Value;

/// Signal types as the `Signaling_WebRtc_v1_0` message carries them: `<type> <connection id> <payload>`.
pub const CONNECT_REQUEST: &str = "CONNECTREQUEST";
pub const CONNECT_RESPONSE: &str = "CONNECTRESPONSE";
pub const CANDIDATE_ADD: &str = "CANDIDATEADD";
pub const CONNECT_ERROR: &str = "CONNECTERROR";

/// Xbox JSON-RPC method names of the signaling service.
pub const RPC_TURN_AUTH: &str = "Signaling_TurnAuth_v1_0";
pub const RPC_SEND_MESSAGE: &str = "Signaling_SendClientMessage_v1_0";
pub const RPC_RECEIVE_MESSAGE: &str = "Signaling_ReceiveMessage_v1_0";
pub const RPC_PING: &str = "System_Ping_v1_0";
pub const RPC_PONG: &str = "System_Pong_v1_0";
pub const RPC_INNER_WEBRTC: &str = "Signaling_WebRtc_v1_0";
pub const RPC_INNER_DELIVERY: &str = "Signaling_DeliveryNotification_V1_0";

pub const SIGNALING_URL: &str =
    "wss://signal.franchise.minecraft-services.net/ws/v1.0/messaging/connect";
pub const SIGNALING_USER_AGENT: &str = "libHttpClient/1.0.0.0";

/// Connect error codes the client shows as InitialConnection-XX (upstream `HttpRelaySignaling`).
pub const ERROR_SERVER_NOT_FOUND: u32 = 1; // InitialConnection-81 (NetherNetSessionNotFound)
pub const ERROR_CONNECT_REQUEST: u32 = 6; // InitialConnection-84 (NetherNetConnectRequest)

#[derive(Debug, Clone, PartialEq)]
pub struct Signal {
    pub kind: String,
    pub connection_id: String,
    pub payload: String,
}

/// `<type> <connection id> <payload>`; None without a type and id, or when the id is not printable ASCII.
pub fn parse_signal(raw: &str) -> Option<Signal> {
    let mut p = raw.splitn(3, ' ');
    let kind = p.next()?;
    let id = p.next()?;
    if id.is_empty() || !id.bytes().all(|c| c > b' ' && c <= b'~') {
        return None;
    }
    Some(Signal {
        kind: kind.to_string(),
        connection_id: id.to_string(),
        payload: p.next().unwrap_or("").to_string(),
    })
}

pub fn connect_response(id: &str, sdp: &str) -> String {
    format!("{CONNECT_RESPONSE} {id} {sdp}")
}

pub fn connect_error(id: &str, code: u32) -> String {
    format!("{CONNECT_ERROR} {id} {code}")
}

/// Drops IPv6 ICE candidate lines so the client only reaches the target over IPv4.
/// An address containing `:` is IPv6 (host names and IPv4 never contain one).
pub fn strip_ipv6_candidates(sdp: &str) -> String {
    let mut lines: Vec<&str> = sdp.split("\r\n").collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let mut out = String::new();
    for line in lines {
        let f: Vec<&str> = line.trim().split(' ').collect();
        if line.starts_with("a=candidate:") && f.len() > 4 && f[4].contains(':') {
            continue;
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out
}

/// HTTP signaling needs every candidate up front: append the trickled ones to the offer.
pub fn complete_sdp(sdp: &str, candidates: &[String]) -> String {
    let mut out = format!("{}\r\n", sdp.trim_end());
    for c in candidates {
        let c = c.trim();
        if !c.is_empty() {
            if !c.starts_with("a=") {
                out.push_str("a=");
            }
            out.push_str(c);
            out.push_str("\r\n");
        }
    }
    out
}

/// Short form of a NetherNet id for logs: enough to tell joins apart, not enough to identify.
pub fn mask(id: &str) -> String {
    let c: Vec<char> = id.chars().collect();
    if c.len() <= 6 {
        return "***".into();
    }
    format!(
        "{}***{}",
        c[..2].iter().collect::<String>(),
        c[c.len() - 2..].iter().collect::<String>()
    )
}

/// A remote-controlled text cut to printable ASCII and `max` characters, safe for a log line.
pub fn printable(s: &str, max: usize) -> String {
    s.chars()
        .take(max)
        .map(|c| if (' '..='~').contains(&c) { c } else { ' ' })
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// One TURN/STUN server from `Signaling_TurnAuth_v1_0`. The relay never opens a WebRTC
/// connection, so these are only counted. Debug never prints credentials.
#[derive(Clone, PartialEq)]
pub struct TurnServer {
    pub urls: Vec<String>,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for TurnServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "TurnServer[{} urls, credentials hidden]",
            self.urls.len()
        )
    }
}

/// Reads `TurnAuthServers` (or `turnAuthServers`); each server has `Urls` and `Username`/`Password`
/// (or `Credential`), in either capitalisation, as upstream accepts them.
pub fn parse_turn_servers(result: &Value) -> Vec<TurnServer> {
    let list = result
        .get("TurnAuthServers")
        .or_else(|| result.get("turnAuthServers"))
        .and_then(Value::as_array);
    let pick = |s: &Value, keys: &[&str]| -> String {
        keys.iter()
            .find_map(|k| s.get(*k).and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    list.map(|l| {
        l.iter()
            .filter_map(|s| {
                let urls: Vec<String> = s
                    .get("Urls")
                    .or_else(|| s.get("urls"))?
                    .as_array()?
                    .iter()
                    .filter_map(|u| u.as_str().map(String::from))
                    .collect();
                Some(TurnServer {
                    urls,
                    username: pick(s, &["Username", "username"]),
                    password: pick(s, &["Password", "password", "Credential", "credential"]),
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// The status document of `GET /v1/join` (upstream `PongData.toJson`).
#[derive(Debug, Clone, PartialEq)]
pub struct Pong {
    pub name: String,
    pub protocol: u32,
    pub version: String,
    pub level: String,
    pub players: u32,
    pub max_players: u32,
    /// 0 Survival, 1 Creative, 2 Adventure.
    pub game_type: u32,
}

impl Pong {
    /// Keys missing from the document stay empty/zero, as upstream falls back to its builder defaults.
    pub fn parse(body: &str) -> Result<Pong, String> {
        let v: Value = serde_json::from_str(body).map_err(|e| format!("not JSON: {e}"))?;
        if !v.is_object() {
            return Err("not a JSON object".into());
        }
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0) as u32;
        Ok(Pong {
            name: s("name"),
            protocol: n("protocol"),
            version: s("version"),
            level: s("level"),
            players: n("players"),
            max_players: n("maxPlayers"),
            game_type: n("gameType"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn signal_parsing_keeps_spaces_in_the_payload_and_rejects_bad_ids() {
        let s = parse_signal("CONNECTREQUEST 123 v=0\r\no=- 1 2 IN IP4 x").unwrap();
        assert_eq!(
            (
                s.kind.as_str(),
                s.connection_id.as_str(),
                s.payload.as_str()
            ),
            ("CONNECTREQUEST", "123", "v=0\r\no=- 1 2 IN IP4 x")
        );
        assert_eq!(parse_signal("CONNECTERROR 9").unwrap().payload, "");
        assert!(parse_signal("CONNECTREQUEST").is_none());
        assert!(parse_signal("CONNECTREQUEST \u{7}x payload").is_none());
        assert!(
            parse_signal("CONNECTREQUEST  payload").is_none(),
            "empty id"
        );
    }

    #[test]
    fn ipv6_candidates_are_stripped_and_the_rest_kept() {
        let sdp = "v=0\r\na=candidate:1 1 udp 2 192.168.0.2 5000 typ host\r\na=candidate:2 1 udp 2 fe80::1 5001 typ host\r\na=candidate:3 1 udp 2 2001:db8::5 5002 typ srflx\r\na=end\r\n";
        assert_eq!(
            strip_ipv6_candidates(sdp),
            "v=0\r\na=candidate:1 1 udp 2 192.168.0.2 5000 typ host\r\na=end\r\n"
        );
    }

    #[test]
    fn trickled_candidates_are_appended_with_the_a_prefix() {
        let out = complete_sdp(
            "v=0\r\na=x\r\n\r\n",
            &[
                "candidate:1 1 udp 2 1.2.3.4 5 typ host".into(),
                " ".into(),
                "a=candidate:2".into(),
            ],
        );
        assert_eq!(
            out,
            "v=0\r\na=x\r\na=candidate:1 1 udp 2 1.2.3.4 5 typ host\r\na=candidate:2\r\n"
        );
    }

    #[test]
    fn turn_servers_parse_both_capitalisations_and_hide_credentials() {
        let r = json!({"TurnAuthServers": [
            {"Username": "u", "Password": "p", "Urls": ["turn:a:3478"]},
            {"username": "u2", "credential": "c2", "urls": ["stun:b"]},
            {"no": "urls"}]});
        let t = parse_turn_servers(&r);
        assert_eq!(t.len(), 2);
        assert_eq!(t[1].password, "c2");
        assert!(!format!("{t:?}").contains("c2"));
        assert!(!format!("{:?}", t[0]).contains("turn:a"));
        assert!(parse_turn_servers(&json!({})).is_empty());
    }

    #[test]
    fn pong_reads_version_and_protocol() {
        let p = Pong::parse(r#"{"dataVersion":7,"name":"Geyser","protocol":2225,"version":"1.26.10","level":"W","players":1,"maxPlayers":8,"gameType":1}"#).unwrap();
        assert_eq!(
            (p.protocol, p.version.as_str(), p.game_type),
            (2225, "1.26.10", 1)
        );
        assert!(Pong::parse("[]").is_err());
        assert!(Pong::parse("nope").is_err());
    }

    #[test]
    fn masking_and_printable() {
        assert_eq!(mask("1234567890123"), "12***23");
        assert_eq!(mask("123"), "***");
        assert_eq!(printable("ok\u{0}\u{1b}[31mx\nline", 200), "ok  [31mx line");
        assert_eq!(printable("abcdef", 3), "abc");
    }
}
