use crate::events::{LogEvent, VersionMismatch};
use serde::Serialize;

pub const NAT_HINT_ANSWERS: u32 = 2;
pub const JOIN_FAILURES_REPORTED: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DiagCode {
    NoJavaRuntime,
    JavaTooOld,
    GeyserDownloadFailed,
    PortInUse,
    GeyserStartFailed,
    FloodgateKey,
    XboxSignInRequired,
    XboxSignInExpired,
    XboxAgeVerification,
    XboxSessionFailed,
    BedrockVersionIncompatible,
    JavaServerUnreachable,
    JavaServerIncompatible,
    RelayUnreachable,
    NatProblem,
    CompanionCrashLoop,
    XboxBroadcasterMissing,
    SignalingUnreachable,
    JoinFailed,
    NetherNetStartFailed,
}

impl DiagCode {
    pub fn key(self) -> &'static str {
        match self {
            DiagCode::NoJavaRuntime => "bedrock.diag.no_java_runtime",
            DiagCode::JavaTooOld => "bedrock.diag.java_too_old",
            DiagCode::GeyserDownloadFailed => "bedrock.diag.geyser_download_failed",
            DiagCode::PortInUse => "bedrock.diag.port_in_use",
            DiagCode::GeyserStartFailed => "bedrock.diag.geyser_start_failed",
            DiagCode::FloodgateKey => "bedrock.diag.floodgate_key",
            DiagCode::XboxSignInRequired => "bedrock.diag.xbox_sign_in_required",
            DiagCode::XboxSignInExpired => "bedrock.diag.xbox_sign_in_expired",
            DiagCode::XboxAgeVerification => "bedrock.diag.xbox_age_verification",
            DiagCode::XboxSessionFailed => "bedrock.diag.xbox_session_failed",
            DiagCode::BedrockVersionIncompatible => "bedrock.diag.bedrock_version_incompatible",
            DiagCode::JavaServerUnreachable => "bedrock.diag.java_server_unreachable",
            DiagCode::JavaServerIncompatible => "bedrock.diag.java_server_incompatible",
            DiagCode::RelayUnreachable => "bedrock.diag.relay_unreachable",
            DiagCode::NatProblem => "bedrock.diag.nat_problem",
            DiagCode::CompanionCrashLoop => "bedrock.diag.companion_crash_loop",
            DiagCode::XboxBroadcasterMissing => "bedrock.diag.xbox_broadcaster_missing",
            DiagCode::SignalingUnreachable => "bedrock.diag.signaling_unreachable",
            DiagCode::JoinFailed => "bedrock.diag.join_failed",
            DiagCode::NetherNetStartFailed => "bedrock.diag.nethernet_start_failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnosis {
    pub code: DiagCode,
    pub title: String,
    pub explanation: String,
    pub suggested_fix: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum JavaStatus {
    #[default]
    Unknown,
    Found {
        major: u32,
    },
    Missing,
    TooOld {
        major: u32,
        minimum: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum XboxAuth {
    #[default]
    Unknown,
    SignInRequired {
        url: String,
        code: String,
    },
    SignedIn,
    Expired {
        url: String,
        code: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub java: JavaStatus,
    pub download_error: Option<String>,
    pub port_in_use: bool,
    pub start_failed: Option<String>,
    pub floodgate_key_problem: bool,
    pub geyser_ready: bool,
    pub xbox_auth: XboxAuth,
    pub xbox_gamertag: Option<String>,
    pub xbox_bedrock_version: Option<String>,
    pub xbox_session_since_ms: Option<u64>,
    pub xbox_session_error: Option<String>,
    pub xbox_age_verification: bool,
    pub version_mismatch: Option<(VersionMismatch, String)>,
    pub java_unreachable: bool,
    pub java_incompatible: bool,
    pub relay_unreachable: bool,
    pub assisted_joins: bool,
    pub connection_attempts: u32,
    pub crash_loop: Option<String>,
    pub broadcaster_missing: bool,
    pub nethernet_failed: Option<String>,
    pub signaling_unreachable: Option<String>,
    pub join_answers: u32,
    pub join_failures: u32,
}

impl Facts {
    pub fn for_start(assisted_joins: bool) -> Facts {
        Facts {
            assisted_joins,
            ..Facts::default()
        }
    }

    pub fn apply(&mut self, event: &LogEvent, now_ms: u64) {
        match event {
            LogEvent::GeyserStarted { .. } => {
                self.start_failed = None;
                self.port_in_use = false;
            }
            LogEvent::GeyserReady => {
                self.geyser_ready = true;
                self.start_failed = None;
                self.port_in_use = false;
                self.crash_loop = None;
                self.signaling_unreachable = None;
            }
            LogEvent::GeyserStopped => self.geyser_ready = false,
            LogEvent::StartFailed { address } => self.start_failed = Some(address.clone()),
            LogEvent::PortInUse => self.port_in_use = true,
            LogEvent::ConnectAttempt { .. } | LogEvent::PlayerConnected { .. } => {
                self.connection_attempts += 1;
            }
            LogEvent::PlayerJoinedJava { .. } => {
                self.java_unreachable = false;
                self.java_incompatible = false;
                self.version_mismatch = None;
                self.floodgate_key_problem = false;
                self.join_answers = 0;
                self.join_failures = 0;
                self.signaling_unreachable = None;
            }
            LogEvent::VersionMismatch { kind, supported } => {
                self.version_mismatch = Some((*kind, supported.clone()));
            }
            LogEvent::JavaUnreachable => self.java_unreachable = true,
            LogEvent::JavaServerIncompatible => self.java_incompatible = true,
            LogEvent::FloodgateKeyProblem => self.floodgate_key_problem = true,
            LogEvent::XboxAuthPrompt { url, code } => {
                self.xbox_session_since_ms = None;
                self.xbox_auth = match self.xbox_auth {
                    XboxAuth::SignedIn | XboxAuth::Expired { .. } => XboxAuth::Expired {
                        url: url.clone(),
                        code: code.clone(),
                    },
                    _ => XboxAuth::SignInRequired {
                        url: url.clone(),
                        code: code.clone(),
                    },
                };
            }
            LogEvent::XboxAuthenticated { gamertag, .. } => {
                self.xbox_auth = XboxAuth::SignedIn;
                self.xbox_gamertag = Some(gamertag.clone());
                self.xbox_age_verification = false;
            }
            LogEvent::XboxSessionPublished { version } => {
                self.xbox_session_error = None;
                if self.xbox_session_since_ms.is_none() {
                    self.xbox_session_since_ms = Some(now_ms);
                }
                if !version.is_empty() {
                    self.xbox_bedrock_version = Some(version.clone());
                }
            }
            LogEvent::NetherNetFailed { message } => self.nethernet_failed = Some(message.clone()),
            LogEvent::XboxOfferReceived => {}
            LogEvent::XboxSignalingOk => self.signaling_unreachable = None,
            LogEvent::XboxJoinAnswered => {
                self.join_answers += 1;
                self.join_failures = 0;
                self.signaling_unreachable = None;
            }
            LogEvent::XboxJoinFailed { .. } => self.join_failures += 1,
            LogEvent::XboxSignalingUnreachable { reason } => {
                self.signaling_unreachable = Some(reason.clone());
            }
            LogEvent::XboxAgeVerification => self.xbox_age_verification = true,
            LogEvent::XboxSessionFailed { message } => {
                self.xbox_session_error = Some(message.clone());
            }
            _ => {}
        }
    }

    pub fn xbox_needs_attention(&self) -> bool {
        !matches!(self.xbox_auth, XboxAuth::Unknown | XboxAuth::SignedIn)
            || self.xbox_session_error.is_some()
            || self.xbox_age_verification
    }
}

fn d(code: DiagCode, title: &str, explanation: String, fix: &str) -> Diagnosis {
    Diagnosis {
        code,
        title: title.to_string(),
        explanation,
        suggested_fix: fix.to_string(),
    }
}

pub fn diagnose(facts: &Facts, _now_ms: u64) -> Vec<Diagnosis> {
    let mut out = Vec::new();
    match &facts.java {
        JavaStatus::Missing => out.push(d(
            DiagCode::NoJavaRuntime,
            "No Java runtime found",
            "The Bedrock bridge runs Geyser, which needs Java. No java executable was found in the configured path, JAVA_HOME or PATH.".into(),
            "Install a recent Java runtime (for example Temurin 21), or set the Java path in the Bedrock settings.",
        )),
        JavaStatus::TooOld { major, minimum } => out.push(d(
            DiagCode::JavaTooOld,
            "Java runtime too old",
            format!("Java {major} was found but Geyser needs Java {minimum} or newer."),
            "Install a newer Java runtime or point the Java path at one.",
        )),
        _ => {}
    }
    if let Some(err) = &facts.download_error {
        out.push(d(
            DiagCode::GeyserDownloadFailed,
            "Could not download the bridge",
            format!("Downloading or verifying a bridge program failed: {err}"),
            "Check the internet connection and retry. A jar can also be provided manually in the Bedrock settings.",
        ));
    }
    if facts.port_in_use {
        out.push(d(
            DiagCode::PortInUse,
            "Bedrock port already in use",
            "Another program (or an earlier bridge that did not exit) already listens on the Bedrock UDP port.".into(),
            "Close the other program, or choose another Bedrock port in the settings.",
        ));
    } else if let Some(addr) = &facts.start_failed {
        out.push(d(
            DiagCode::GeyserStartFailed,
            "Geyser could not start",
            format!("Geyser reported that it failed to start on {addr}."),
            "Read the connection log for the cause, then retry.",
        ));
    }
    if facts.floodgate_key_problem {
        out.push(d(
            DiagCode::FloodgateKey,
            "Floodgate key problem",
            "Geyser cannot read or use the Floodgate key, so Bedrock players cannot be authenticated as Floodgate players.".into(),
            "Regenerate the key by restarting the bridge, or switch to offline authentication for a private world.",
        ));
    }
    match &facts.xbox_auth {
        XboxAuth::SignInRequired { url, code } => out.push(d(
            DiagCode::XboxSignInRequired,
            "Xbox sign-in required",
            format!(
                "Friends cannot see this world until the host Xbox account signs in. {}",
                sign_in_hint(url, code)
            ),
            "Open the sign-in page and enter the code, using the Microsoft account that Bedrock friends will add.",
        )),
        XboxAuth::Expired { url, code } => out.push(d(
            DiagCode::XboxSignInExpired,
            "Xbox sign-in expired",
            format!(
                "The Xbox session of the host account expired or was revoked, so friends no longer see the world. {}",
                sign_in_hint(url, code)
            ),
            "Sign in again with the same Microsoft account.",
        )),
        _ => {}
    }
    if facts.xbox_age_verification {
        out.push(d(
            DiagCode::XboxAgeVerification,
            "Xbox account needs age verification",
            "Xbox refused the sign-in because the account requires age verification.".into(),
            "Sign in at xbox.com with that account and complete the age verification, then restart the bridge.",
        ));
    }
    if let Some(err) = &facts.xbox_session_error
        && facts.xbox_auth == XboxAuth::SignedIn
    {
        out.push(d(
            DiagCode::XboxSessionFailed,
            "Xbox session could not be updated",
            format!("The friends broadcaster reported: {err}"),
            "It retries by itself. If it persists, stop and start the bridge.",
        ));
    }
    if let Some((kind, supported)) = &facts.version_mismatch {
        let list = if supported.is_empty() {
            "an unknown range".to_string()
        } else {
            supported.clone()
        };
        out.push(match kind {
            VersionMismatch::ClientOutdated => d(
                DiagCode::BedrockVersionIncompatible,
                "Friend's Bedrock version is too old",
                format!("A Bedrock player tried to join with a version this Geyser build does not support. Supported Bedrock versions: {list}."),
                "Ask the friend to update Minecraft Bedrock Edition.",
            ),
            VersionMismatch::GeyserOutdated => d(
                DiagCode::BedrockVersionIncompatible,
                "Friend's Bedrock version is too new",
                format!("A Bedrock player tried to join with a version newer than this Geyser build supports. Supported Bedrock versions: {list}."),
                "Update the bridge (delete the cached Geyser jar so the latest build is downloaded), or ask the friend to use a supported version.",
            ),
        });
    }
    if facts.java_unreachable {
        out.push(d(
            DiagCode::JavaServerUnreachable,
            "Java world not reachable",
            "Geyser could not connect to the Horizon server on this machine. The world may be closed, or the Java port in the Bedrock settings does not match the LAN port.".into(),
            "Open the world to LAN first, and check that the Java port matches the port the world listens on.",
        ));
    }
    if facts.java_incompatible {
        out.push(d(
            DiagCode::JavaServerIncompatible,
            "Java protocol mismatch",
            "The Horizon server does not speak the Java version this Geyser build connects with."
                .into(),
            "Update the bridge, or wait for a Geyser build that supports this Java version.",
        ));
    }
    if facts.relay_unreachable {
        out.push(d(
            DiagCode::RelayUnreachable,
            "Relay unreachable",
            "The relay used for Java friends could not be reached. Bedrock friends are not affected.".into(),
            "Check the internet connection and the relay address, then retry.",
        ));
    }
    if let Some(msg) = &facts.crash_loop {
        out.push(d(
            DiagCode::CompanionCrashLoop,
            "A bridge program keeps stopping",
            format!("A bridge process stopped repeatedly and was given up on: {msg}"),
            "Read the connection log for the cause, then stop and start the bridge.",
        ));
    }
    if facts.broadcaster_missing {
        out.push(d(
            DiagCode::XboxBroadcasterMissing,
            "Xbox broadcaster not installed",
            "Friends cannot find this world in their friends list because the separate program perforizon-xbox-broadcast was not found. It is not part of Horizon (it is GPL-3.0 licensed) and has to be installed by you.".into(),
            "Put perforizon-xbox-broadcast next to the game executable or in the bridge data folder, or set its path in the Bedrock settings. See docs/bedrock-friends.md.",
        ));
    }
    if let Some(msg) = &facts.nethernet_failed {
        out.push(d(
            DiagCode::NetherNetStartFailed,
            "Geyser could not start NetherNet",
            format!("Friends join over NetherNet and Geyser reported: {msg}"),
            "Check that the Bedrock port is free for TCP and UDP and that webrtc_port differs from bedrock_port when RakNet is kept, then restart the bridge.",
        ));
    }
    if let Some(why) = &facts.signaling_unreachable {
        out.push(d(
            DiagCode::SignalingUnreachable,
            "Geyser signaling unreachable",
            format!("The Xbox broadcaster could not hand a friend's join offer to Geyser's signaling on this PC: {why}"),
            "Wait until Geyser is running. If it keeps failing, check that nothing else uses the Bedrock TCP port and that a firewall does not block loopback.",
        ));
    } else if facts.join_failures >= JOIN_FAILURES_REPORTED {
        out.push(d(
            DiagCode::JoinFailed,
            "Joins from the friends list fail",
            format!(
                "{} join attempts in a row failed while handing the offer to Geyser.",
                facts.join_failures
            ),
            "Read the connection log for the reason, update the bridge, and check the Geyser version against the friends' Bedrock version.",
        ));
    }
    if facts.join_answers >= NAT_HINT_ANSWERS
        && facts.connection_attempts == 0
        && facts.xbox_auth == XboxAuth::SignedIn
    {
        let fix = if facts.assisted_joins {
            "Forward the NetherNet UDP port (the Bedrock port, or webrtc_port) on the router and allow it in the Windows firewall, and set advertise_addresses to your public address."
        } else {
            "Allow the NetherNet UDP port (the Bedrock port, or webrtc_port) in the Windows firewall and forward it on the router, or try assisted joins in the Bedrock settings (it uses a third-party signaling service)."
        };
        out.push(d(
            DiagCode::NatProblem,
            "Friends may be unable to reach this PC",
            format!("{} friend join offers were answered but no Bedrock player has reached Geyser. The Xbox signaling works; the WebRTC connection over UDP between the friend and this PC does not, usually because of strict NAT, CGNAT or a firewall.", facts.join_answers),
            fix,
        ));
    }
    out
}

fn sign_in_hint(url: &str, code: &str) -> String {
    if url.is_empty() || code.is_empty() {
        "Check the connection log for the sign-in code.".to_string()
    } else {
        format!("Open {url} and enter the code {code}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(f: &Facts, now: u64) -> Vec<DiagCode> {
        diagnose(f, now).into_iter().map(|d| d.code).collect()
    }

    #[test]
    fn healthy_state_has_no_diagnosis() {
        let mut f = Facts::for_start(false);
        f.java = JavaStatus::Found { major: 21 };
        f.apply(&LogEvent::GeyserReady, 0);
        assert!(codes(&f, 1_000_000).is_empty());
    }

    #[test]
    fn missing_and_old_java() {
        let mut f = Facts {
            java: JavaStatus::Missing,
            ..Facts::default()
        };
        assert_eq!(codes(&f, 0), [DiagCode::NoJavaRuntime]);
        f.java = JavaStatus::TooOld {
            major: 8,
            minimum: 21,
        };
        let d = diagnose(&f, 0);
        assert_eq!(d[0].code, DiagCode::JavaTooOld);
        assert!(d[0].explanation.contains("Java 8") && d[0].explanation.contains("21"));
    }

    #[test]
    fn download_failure_and_port_conflicts() {
        let mut f = Facts {
            download_error: Some("timeout".into()),
            ..Facts::default()
        };
        f.apply(&LogEvent::PortInUse, 0);
        f.apply(
            &LogEvent::StartFailed {
                address: "0.0.0.0:19132".into(),
            },
            0,
        );
        assert_eq!(
            codes(&f, 0),
            [DiagCode::GeyserDownloadFailed, DiagCode::PortInUse]
        );
        f.apply(&LogEvent::GeyserReady, 0);
        assert_eq!(codes(&f, 0), [DiagCode::GeyserDownloadFailed]);
    }

    #[test]
    fn first_prompt_is_sign_in_required_a_later_one_is_expiry() {
        let mut f = Facts::default();
        let prompt = LogEvent::XboxAuthPrompt {
            url: "https://www.microsoft.com/link".into(),
            code: "ZZ99".into(),
        };
        f.apply(&prompt, 0);
        let d = diagnose(&f, 0);
        assert_eq!(d[0].code, DiagCode::XboxSignInRequired);
        assert!(d[0].explanation.contains("ZZ99"));
        f.apply(
            &LogEvent::XboxAuthenticated {
                gamertag: "Host".into(),
                xuid: "1".into(),
            },
            10,
        );
        assert!(codes(&f, 10).is_empty());
        f.apply(&prompt, 30);
        let d = diagnose(&f, 30);
        assert_eq!(d[0].code, DiagCode::XboxSignInExpired);
        assert!(d[0].explanation.contains("ZZ99"));
        assert!(f.xbox_needs_attention());
    }

    #[test]
    fn age_verification_and_session_errors() {
        let mut f = Facts::default();
        f.apply(&LogEvent::XboxAgeVerification, 0);
        assert_eq!(codes(&f, 0), [DiagCode::XboxAgeVerification]);
        let mut g = Facts::default();
        g.apply(
            &LogEvent::XboxAuthenticated {
                gamertag: "H".into(),
                xuid: "1".into(),
            },
            0,
        );
        g.apply(
            &LogEvent::XboxSessionFailed {
                message: "Failed to update session".into(),
            },
            1,
        );
        assert_eq!(codes(&g, 1), [DiagCode::XboxSessionFailed]);
        g.apply(
            &LogEvent::XboxSessionPublished {
                version: String::new(),
            },
            2,
        );
        assert!(codes(&g, 2).is_empty());
    }

    #[test]
    fn bedrock_version_mismatch_mentions_the_supported_range_and_clears_on_join() {
        let mut f = Facts::default();
        f.apply(
            &LogEvent::VersionMismatch {
                kind: VersionMismatch::ClientOutdated,
                supported: "26.40 - 26.60".into(),
            },
            0,
        );
        let d = diagnose(&f, 0);
        assert_eq!(d[0].code, DiagCode::BedrockVersionIncompatible);
        assert!(d[0].explanation.contains("26.40 - 26.60"));
        assert!(d[0].title.contains("too old"));
        f.apply(
            &LogEvent::VersionMismatch {
                kind: VersionMismatch::GeyserOutdated,
                supported: String::new(),
            },
            0,
        );
        assert!(diagnose(&f, 0)[0].title.contains("too new"));
        f.apply(
            &LogEvent::PlayerJoinedJava {
                name: "a".into(),
                java_name: "a".into(),
            },
            0,
        );
        assert!(codes(&f, 0).is_empty());
    }

    #[test]
    fn java_server_and_relay() {
        let mut f = Facts::default();
        f.apply(&LogEvent::JavaUnreachable, 0);
        f.relay_unreachable = true;
        assert_eq!(
            codes(&f, 0),
            [DiagCode::JavaServerUnreachable, DiagCode::RelayUnreachable]
        );
        f.apply(
            &LogEvent::PlayerJoinedJava {
                name: "a".into(),
                java_name: "a".into(),
            },
            0,
        );
        assert_eq!(codes(&f, 0), [DiagCode::RelayUnreachable]);
    }

    fn signed_in() -> Facts {
        let mut f = Facts::for_start(false);
        f.apply(
            &LogEvent::XboxAuthenticated {
                gamertag: "H".into(),
                xuid: "1".into(),
            },
            0,
        );
        f
    }

    #[test]
    fn nat_hint_needs_answered_offers_and_no_player_reaching_geyser() {
        let mut f = signed_in();
        f.apply(&LogEvent::XboxJoinAnswered, 1);
        assert!(codes(&f, 1).is_empty());
        f.apply(&LogEvent::XboxJoinAnswered, 2);
        let d = diagnose(&f, 2);
        assert_eq!(d[0].code, DiagCode::NatProblem);
        assert!(d[0].suggested_fix.contains("assisted joins"));
        let mut assisted = f.clone();
        assisted.assisted_joins = true;
        assert!(
            !diagnose(&assisted, 2)[0]
                .suggested_fix
                .contains("assisted joins")
        );
        f.apply(&LogEvent::ConnectAttempt { who: "Alex".into() }, 3);
        assert!(codes(&f, 3).is_empty());
    }

    #[test]
    fn failed_offers_and_unreachable_signaling_are_diagnosed() {
        let mut f = signed_in();
        let fail = LogEvent::XboxJoinFailed {
            reason: "timeout".into(),
        };
        f.apply(&fail, 1);
        f.apply(&fail, 2);
        assert!(codes(&f, 2).is_empty());
        f.apply(&fail, 3);
        assert_eq!(codes(&f, 3), [DiagCode::JoinFailed]);
        f.apply(
            &LogEvent::XboxSignalingUnreachable {
                reason: "connection refused".into(),
            },
            4,
        );
        let d = diagnose(&f, 4);
        assert_eq!(codes(&f, 4), [DiagCode::SignalingUnreachable]);
        assert!(d[0].explanation.contains("connection refused"));
        f.apply(&LogEvent::GeyserReady, 5);
        assert_eq!(codes(&f, 5), [DiagCode::JoinFailed]);
        f.apply(&LogEvent::XboxJoinAnswered, 6);
        assert!(codes(&f, 6).is_empty());
    }

    #[test]
    fn missing_broadcaster_and_nethernet_start_failures() {
        let mut f = Facts {
            broadcaster_missing: true,
            ..Facts::default()
        };
        f.apply(
            &LogEvent::NetherNetFailed {
                message: "NetherNet will not start!".into(),
            },
            0,
        );
        assert_eq!(
            codes(&f, 0),
            [
                DiagCode::XboxBroadcasterMissing,
                DiagCode::NetherNetStartFailed
            ]
        );
    }

    #[test]
    fn crash_loop_and_stable_keys() {
        let f = Facts {
            crash_loop: Some("exit code 1".into()),
            ..Facts::default()
        };
        let d = diagnose(&f, 0);
        assert_eq!(d[0].code, DiagCode::CompanionCrashLoop);
        assert!(d[0].explanation.contains("exit code 1"));
        assert_eq!(d[0].code.key(), "bedrock.diag.companion_crash_loop");
    }
}
