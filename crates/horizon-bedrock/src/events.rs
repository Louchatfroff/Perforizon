use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Source {
    Bridge,
    Geyser,
    Xbox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VersionMismatch {
    ClientOutdated,
    GeyserOutdated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    GeyserStarted {
        port: Option<u16>,
    },
    GeyserReady,
    GeyserStopped,
    StartFailed {
        address: String,
    },
    PortInUse,
    ConnectAttempt {
        who: String,
    },
    PlayerConnected {
        name: String,
    },
    PlayerJoinedJava {
        name: String,
        java_name: String,
    },
    PlayerLeft {
        name: String,
        reason: String,
    },
    BedrockDisconnected {
        reason: String,
    },
    VersionMismatch {
        kind: VersionMismatch,
        supported: String,
    },
    JavaUnreachable,
    JavaServerIncompatible,
    FloodgateKeyProblem,
    NetherNetFailed {
        message: String,
    },
    XboxAuthPrompt {
        url: String,
        code: String,
    },
    XboxAuthenticated {
        gamertag: String,
        xuid: String,
    },
    XboxSessionPublished {
        version: String,
    },
    XboxAgeVerification,
    XboxSessionFailed {
        message: String,
    },
    XboxOfferReceived,
    XboxJoinAnswered,
    XboxJoinFailed {
        reason: String,
    },
    XboxSignalingOk,
    XboxSignalingUnreachable {
        reason: String,
    },
    Other,
}

pub fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for n in chars.by_ref() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

pub fn split_level(clean: &str) -> (LogLevel, &str) {
    let trimmed = clean.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        let tag = &rest[..end];
        let level = if tag.contains("ERROR") || tag.contains("FATAL") {
            Some(LogLevel::Error)
        } else if tag.contains("WARN") {
            Some(LogLevel::Warn)
        } else if tag.contains("DEBUG") || tag.contains("TRACE") {
            Some(LogLevel::Debug)
        } else if tag.contains("INFO") {
            Some(LogLevel::Info)
        } else {
            None
        };
        if let Some(l) = level {
            return (l, rest[end + 1..].trim());
        }
    }
    (LogLevel::Info, trimmed)
}

fn after<'a>(s: &'a str, marker: &str) -> Option<&'a str> {
    s.find(marker).map(|i| &s[i + marker.len()..])
}

fn before<'a>(s: &'a str, marker: &str) -> Option<&'a str> {
    s.find(marker).map(|i| &s[..i])
}

fn last_word_before<'a>(s: &'a str, marker: &str) -> Option<&'a str> {
    before(s, marker).map(str::trim)
}

fn parse_port(tail: &str) -> Option<u16> {
    let digits: String = tail
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

pub fn parse_geyser_line(raw: &str) -> (LogLevel, LogEvent) {
    let clean = strip_ansi(raw);
    let (level, msg) = split_level(&clean);
    (level, parse_geyser_message(msg))
}

fn parse_geyser_message(msg: &str) -> LogEvent {
    if let Some(tail) = after(msg, "Started Geyser on UDP port ") {
        return LogEvent::GeyserStarted {
            port: parse_port(tail),
        };
    }
    if let Some(tail) = after(msg, "Started Geyser on ") {
        let port = tail.rsplit_once(':').and_then(|(_, p)| parse_port(p));
        return LogEvent::GeyserStarted { port };
    }
    if msg.contains("Done (") && msg.contains("s)!") {
        return LogEvent::GeyserReady;
    }
    if msg.contains("Geyser shutdown successfully") {
        return LogEvent::GeyserStopped;
    }
    if let Some(tail) = after(msg, "Failed to start Geyser on ") {
        return LogEvent::StartFailed {
            address: tail.trim().to_string(),
        };
    }
    if msg.contains("Address already in use") || msg.contains("BindException") {
        return LogEvent::PortInUse;
    }
    if let Some(tail) = after(msg, "Player connected with username ") {
        return LogEvent::PlayerConnected {
            name: tail.trim().to_string(),
        };
    }
    if let Some(who) = last_word_before(msg, " tried to connect!") {
        return LogEvent::ConnectAttempt {
            who: who.to_string(),
        };
    }
    if msg.contains("has connected to the Java server")
        || msg.contains("has connected to remote java server")
    {
        let name = before(msg, " (logged in as: ").unwrap_or("").trim();
        let java = after(msg, "(logged in as: ")
            .and_then(|t| before(t, ")"))
            .unwrap_or("")
            .trim();
        if !name.is_empty() {
            return LogEvent::PlayerJoinedJava {
                name: name.to_string(),
                java_name: if java.is_empty() { name } else { java }.to_string(),
            };
        }
    }
    for marker in [
        " has disconnected from the Java server because of ",
        " has disconnected from remote Java server on address ",
    ] {
        if let Some(name) = before(msg, marker) {
            let reason = after(msg, " because of ").unwrap_or("").trim();
            return LogEvent::PlayerLeft {
                name: name.trim().to_string(),
                reason: reason.to_string(),
            };
        }
    }
    if let Some(tail) = after(msg, "has disconnected for reason ") {
        return LogEvent::BedrockDisconnected {
            reason: tail.trim().to_string(),
        };
    }
    if let Some(tail) = after(msg, "Outdated Bedrock client!") {
        return LogEvent::VersionMismatch {
            kind: VersionMismatch::ClientOutdated,
            supported: after(tail, "versions:").unwrap_or("").trim().to_string(),
        };
    }
    if let Some(tail) = after(msg, "Outdated Geyser proxy!") {
        return LogEvent::VersionMismatch {
            kind: VersionMismatch::GeyserOutdated,
            supported: after(tail, "versions:").unwrap_or("").trim().to_string(),
        };
    }
    if msg.contains("Could not reach the Java Edition server") {
        return LogEvent::JavaUnreachable;
    }
    if msg.contains("does not support Java Edition") {
        return LogEvent::JavaServerIncompatible;
    }
    if msg.contains("Is Floodgate set up correctly")
        || msg.contains("Error while reading Floodgate key file")
        || msg.contains("the public key is missing")
        || msg.contains("Failed to encrypt message")
    {
        return LogEvent::FloodgateKeyProblem;
    }
    if msg.contains("NetherNet will not start")
        || msg.contains("Built-in signaling will not start")
        || msg.contains("Built-in signaling could not start")
    {
        return LogEvent::NetherNetFailed {
            message: msg.to_string(),
        };
    }
    LogEvent::Other
}

pub type Parsed = (LogLevel, LogEvent, String);

pub fn parse_line(source: Source, raw: &str) -> Parsed {
    match source {
        Source::Xbox => parse_xbox_line(raw),
        _ => {
            let clean = strip_ansi(raw);
            let (level, msg) = split_level(&clean);
            (level, parse_geyser_message(msg), msg.to_string())
        }
    }
}

fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn reason_of(v: &Value) -> String {
    ["reason", "error", "msg", "message"]
        .iter()
        .map(|k| field(v, k))
        .find(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string()
}

pub fn parse_xbox_line(raw: &str) -> Parsed {
    let clean = strip_ansi(raw);
    let Ok(v) = serde_json::from_str::<Value>(clean.trim()) else {
        return (LogLevel::Debug, LogEvent::Other, clean.trim().to_string());
    };
    let info = |e: LogEvent, t: String| (LogLevel::Info, e, t);
    match field(&v, "event") {
        "starting" => info(
            LogEvent::Other,
            format!("Xbox broadcaster {} starting", field(&v, "version")),
        ),
        "signin_required" => {
            let (url, code) = (field(&v, "url"), field(&v, "code"));
            info(
                LogEvent::XboxAuthPrompt {
                    url: url.into(),
                    code: code.into(),
                },
                format!("Xbox sign-in needed: open {url} and enter the code {code}"),
            )
        }
        "signed_in" => {
            let (tag, xuid) = (field(&v, "gamertag"), field(&v, "xuid"));
            info(
                LogEvent::XboxAuthenticated {
                    gamertag: tag.into(),
                    xuid: xuid.into(),
                },
                format!("Signed in to Xbox as {tag}"),
            )
        }
        "session_published" => info(
            LogEvent::XboxSessionPublished {
                version: field(&v, "version").into(),
            },
            "Xbox session published".into(),
        ),
        "session_error" => {
            let reason = reason_of(&v);
            let event = if reason.to_lowercase().contains("age verification") {
                LogEvent::XboxAgeVerification
            } else {
                LogEvent::XboxSessionFailed {
                    message: reason.clone(),
                }
            };
            (
                LogLevel::Error,
                event,
                format!("Xbox session error: {reason}"),
            )
        }
        "join_offer_received" => info(
            LogEvent::XboxOfferReceived,
            "A friend's join offer arrived".into(),
        ),
        "join_answered" => info(
            LogEvent::XboxJoinAnswered,
            "A friend's join was relayed to Geyser".into(),
        ),
        "join_failed" => {
            let reason = reason_of(&v);
            (
                LogLevel::Warn,
                LogEvent::XboxJoinFailed {
                    reason: reason.clone(),
                },
                format!("A friend's join failed: {reason}"),
            )
        }
        "signaling_target_ok" => info(
            LogEvent::XboxSignalingOk,
            "Geyser's signaling answered".into(),
        ),
        "signaling_connected" => info(
            LogEvent::Other,
            "Xbox signaling connected, friends can send join offers".into(),
        ),
        "signaling_disconnected" => (
            LogLevel::Warn,
            LogEvent::Other,
            format!("Xbox signaling disconnected ({})", field(&v, "reason")),
        ),
        "signaling_target_unreachable" => {
            let reason = reason_of(&v);
            (
                LogLevel::Error,
                LogEvent::XboxSignalingUnreachable {
                    reason: reason.clone(),
                },
                format!("Geyser's signaling is unreachable: {reason}"),
            )
        }
        "friend_added"
        | "friend_request_sent"
        | "friend_removed"
        | "friend_restricted"
        | "friend_list_full" => {
            let name = field(&v, "event").replace('_', " ");
            info(
                LogEvent::Other,
                format!("Xbox {name}: {}", field(&v, "gamertag")),
            )
        }
        "log" => {
            let level = match field(&v, "level") {
                "error" => LogLevel::Error,
                "warn" | "warning" => LogLevel::Warn,
                "debug" => LogLevel::Debug,
                _ => LogLevel::Info,
            };
            (level, LogEvent::Other, field(&v, "msg").to_string())
        }
        "stopped" => info(
            LogEvent::Other,
            format!("Xbox broadcaster stopped ({})", field(&v, "reason")),
        ),
        "status" => (LogLevel::Debug, LogEvent::Other, "status".into()),
        other => (LogLevel::Debug, LogEvent::Other, format!("event {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(line: &str) -> LogEvent {
        parse_geyser_line(line).1
    }

    fn x(line: &str) -> LogEvent {
        parse_xbox_line(line).1
    }

    #[test]
    fn ansi_and_level_prefix_are_removed() {
        let raw = "\u{1b}[32m[18:22:01 INFO]\u{1b}[m Player connected with username Steve\r";
        assert_eq!(
            strip_ansi(raw),
            "[18:22:01 INFO] Player connected with username Steve"
        );
        assert_eq!(
            parse_geyser_line(raw),
            (
                LogLevel::Info,
                LogEvent::PlayerConnected {
                    name: "Steve".into()
                }
            )
        );
        assert_eq!(
            split_level("[12:00:00 ERROR] boom"),
            (LogLevel::Error, "boom")
        );
        assert_eq!(split_level("no prefix").0, LogLevel::Info);
    }

    #[test]
    fn startup_lines() {
        assert_eq!(
            g("[INFO] Started Geyser on UDP port 19132"),
            LogEvent::GeyserStarted { port: Some(19132) }
        );
        assert_eq!(
            g("[INFO] Started Geyser on 0.0.0.0:19133"),
            LogEvent::GeyserStarted { port: Some(19133) }
        );
        assert_eq!(
            g("[INFO] Done (4.213s)! Run /geyser help for help!"),
            LogEvent::GeyserReady
        );
        assert_eq!(
            g("[ERROR] Failed to start Geyser on 0.0.0.0:19132"),
            LogEvent::StartFailed {
                address: "0.0.0.0:19132".into()
            }
        );
        assert_eq!(
            g("[ERROR] java.net.BindException: Address already in use: bind"),
            LogEvent::PortInUse
        );
        assert_eq!(
            g("[INFO] Geyser shutdown successfully."),
            LogEvent::GeyserStopped
        );
    }

    #[test]
    fn player_lines() {
        assert_eq!(
            g("[INFO] .Steve (logged in as: .Steve) has connected to the Java server"),
            LogEvent::PlayerJoinedJava {
                name: ".Steve".into(),
                java_name: ".Steve".into()
            }
        );
        assert_eq!(
            g("[INFO] Steve Jobs (logged in as: .Steve_Jobs) has connected to the Java server"),
            LogEvent::PlayerJoinedJava {
                name: "Steve Jobs".into(),
                java_name: ".Steve_Jobs".into()
            }
        );
        assert_eq!(
            g("[INFO] Steve has disconnected from the Java server because of Disconnected"),
            LogEvent::PlayerLeft {
                name: "Steve".into(),
                reason: "Disconnected".into()
            }
        );
        assert_eq!(
            g("[INFO] Alex tried to connect!"),
            LogEvent::ConnectAttempt { who: "Alex".into() }
        );
        assert_eq!(
            g("[INFO] Bedrock user with ip: 1.2.3.4 has disconnected for reason timed out"),
            LogEvent::BedrockDisconnected {
                reason: "timed out".into()
            }
        );
    }

    #[test]
    fn version_mismatch_lines_carry_the_supported_list() {
        assert_eq!(
            g(
                "[WARN] Outdated Bedrock client! This server supports the following Bedrock versions: 26.40 - 26.60"
            ),
            LogEvent::VersionMismatch {
                kind: VersionMismatch::ClientOutdated,
                supported: "26.40 - 26.60".into()
            }
        );
        assert_eq!(
            g("Outdated Geyser proxy! This server supports the following Bedrock versions: 26.40"),
            LogEvent::VersionMismatch {
                kind: VersionMismatch::GeyserOutdated,
                supported: "26.40".into()
            }
        );
    }

    #[test]
    fn failure_lines() {
        assert_eq!(
            g(
                "Could not reach the Java Edition server! It is either not running or not accepting connections."
            ),
            LogEvent::JavaUnreachable
        );
        assert_eq!(
            g("Auth-type set to Floodgate and the public key is missing!"),
            LogEvent::FloodgateKeyProblem
        );
        assert_eq!(
            g(
                "This server does not support Java Edition 26.3, which is required for Geyser to connect."
            ),
            LogEvent::JavaServerIncompatible
        );
        assert_eq!(g("[INFO] something unrelated"), LogEvent::Other);
    }

    #[test]
    fn geyser_nethernet_failures_are_recognised() {
        assert!(matches!(
            g(
                "[ERROR] NetherNet will not start! With the \"both\" transport, RakNet and NetherNet each need their own UDP port"
            ),
            LogEvent::NetherNetFailed { .. }
        ));
        assert!(matches!(
            g("[ERROR] Built-in signaling will not start! port in use"),
            LogEvent::NetherNetFailed { .. }
        ));
    }

    #[test]
    fn broadcaster_sign_in_and_identity_events() {
        assert_eq!(
            x(
                r#"{"ts":1,"event":"signin_required","code":"AB12CD34","url":"https://www.microsoft.com/link","expires_in":900}"#
            ),
            LogEvent::XboxAuthPrompt {
                url: "https://www.microsoft.com/link".into(),
                code: "AB12CD34".into()
            }
        );
        assert_eq!(
            x(r#"{"ts":2,"event":"signed_in","gamertag":"HostTag","xuid":"2535428693106128"}"#),
            LogEvent::XboxAuthenticated {
                gamertag: "HostTag".into(),
                xuid: "2535428693106128".into()
            }
        );
        assert_eq!(
            x(r#"{"event":"session_published","session_id":"s","version":"26.50","players":0}"#),
            LogEvent::XboxSessionPublished {
                version: "26.50".into()
            }
        );
    }

    #[test]
    fn broadcaster_errors_and_join_events() {
        assert!(matches!(
            x(r#"{"event":"session_error","reason":"update failed: HTTP 500"}"#),
            LogEvent::XboxSessionFailed { message } if message.contains("500")
        ));
        assert_eq!(
            x(r#"{"event":"session_error","reason":"the account requires Age Verification"}"#),
            LogEvent::XboxAgeVerification
        );
        assert_eq!(
            x(r#"{"event":"join_offer_received","from_masked":"ab..yz"}"#),
            LogEvent::XboxOfferReceived
        );
        assert_eq!(
            x(r#"{"event":"join_answered"}"#),
            LogEvent::XboxJoinAnswered
        );
        assert_eq!(
            x(r#"{"event":"join_failed","error":"timeout"}"#),
            LogEvent::XboxJoinFailed {
                reason: "timeout".into()
            }
        );
        assert!(matches!(
            x(r#"{"event":"signaling_target_unreachable","reason":"connection refused"}"#),
            LogEvent::XboxSignalingUnreachable { reason } if reason == "connection refused"
        ));
    }

    #[test]
    fn other_broadcaster_lines_are_log_text_only() {
        let (level, event, text) =
            parse_xbox_line(r#"{"event":"log","level":"warn","msg":"slow"}"#);
        assert_eq!(
            (level, event, text.as_str()),
            (LogLevel::Warn, LogEvent::Other, "slow")
        );
        let (level, event, text) =
            parse_xbox_line("To sign in, open https://www.microsoft.com/link and enter the code A");
        assert_eq!((level, event), (LogLevel::Debug, LogEvent::Other));
        assert!(text.starts_with("To sign in"));
        let (_, event, text) =
            parse_xbox_line(r#"{"event":"friend_added","gamertag":"Alex","xuid":"1"}"#);
        assert_eq!(event, LogEvent::Other);
        assert_eq!(text, "Xbox friend added: Alex");
    }
}
