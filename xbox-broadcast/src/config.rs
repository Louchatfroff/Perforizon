// Copyright (C) rtm516, na4ma4, Clement Raynaud (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! TOML configuration. Keys mirror MCXboxBroadcast's `config.yml` (kebab-case).
//! Part of perforizon-xbox-broadcast, GPL-3.0-only.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    pub target: Target,
    pub session: Session,
    pub signaling: Signaling,
    pub friends: Friends,
    pub debug: bool,
}

/// The server that terminates WebRTC (Geyser Standalone): offers are relayed to its HTTP
/// signaling at `<scheme>://host:port/v1/join`, and it is queried for MOTD, players and version.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "kebab-case")]
pub struct Target {
    #[serde(alias = "address")]
    pub host: String,
    pub port: u16,
    /// Use https:// for the signaling endpoint (the server must serve TLS and be addressed by the certificate's name).
    pub https: bool,
    /// Ask the server for MOTD, players and version before every session update
    /// (`GET /v1/join`, then a RakNet ping).
    pub query: bool,
    /// Timeout of the status requests (HTTP probe and RakNet ping).
    pub ping_timeout_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "kebab-case")]
pub struct Signaling {
    /// Relay IPv6 ICE candidates to the target. When false they are stripped so players connect over IPv4.
    pub allow_ipv6: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "kebab-case")]
pub struct Session {
    /// Seconds between session updates (minimum 20).
    pub update_interval: u64,
    pub host_name: String,
    pub world_name: String,
    /// Survival, Creative or Adventure.
    pub game_mode: String,
    pub players: u32,
    pub max_players: u32,
    /// Hide the old session from friends after a rotation (BroadcastSetting 1, invite_only).
    pub hide_old_sessions: bool,
    /// Minecraft version string advertised and sent to Minecraft services. No default: it is
    /// read from the target (`GET /v1/join` field `version`, or the RakNet pong) unless set here.
    pub minecraft_version: Option<String>,
    /// Game version sent to Minecraft services when it must differ from the advertised one. It is tried
    /// first; known Bedrock versions of the target's protocol and rounded variants follow.
    pub auth_game_version: Option<String>,
    /// Bedrock protocol number advertised. Set together with `minecraft-version`.
    pub protocol: Option<u32>,
    /// Prefer the version and protocol the target reports over the two values above.
    pub use_target_version: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "kebab-case")]
pub struct Friends {
    pub auto_friend: bool,
    pub initial_invite: bool,
    /// Seconds between pending friend request checks (minimum 20).
    pub update_interval: u64,
    /// Unfriend players not seen for `expiry-days`. Needs the join relay to record sightings,
    /// so it is off by default (see README).
    pub expiry_enabled: bool,
    pub expiry_days: u64,
    pub expiry_check: u64,
}

impl Default for Target {
    fn default() -> Self {
        Target {
            host: "127.0.0.1".into(),
            port: 19132,
            https: false,
            query: true,
            ping_timeout_ms: 1500,
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Session {
            update_interval: 30,
            host_name: "Perforizon".into(),
            world_name: "Perforizon".into(),
            game_mode: "Survival".into(),
            players: 0,
            max_players: 20,
            hide_old_sessions: true,
            minecraft_version: None,
            auth_game_version: None,
            protocol: None,
            use_target_version: true,
        }
    }
}

impl Default for Friends {
    fn default() -> Self {
        Friends {
            auto_friend: true,
            initial_invite: true,
            update_interval: 60,
            expiry_enabled: false,
            expiry_days: 15,
            expiry_check: 1800,
        }
    }
}

pub const DEFAULT_TOML: &str = r#"# perforizon-xbox-broadcast configuration (GPL-3.0 port of MCXboxBroadcast).
# Every key is optional; missing keys use the value shown here.

# Print debug lines in the JSON log.
debug = false

[target]
# The server that terminates WebRTC (Geyser Standalone with NetherNet). Join offers are relayed to
# <scheme>://host:port/v1/join/<id>; it is also asked for MOTD, players and version.
host = "127.0.0.1"
port = 19132
https = false
# Ask the server before each session update. If it does not answer the [session] values are used.
query = true
ping-timeout-ms = 1500

[signaling]
# Relay IPv6 ICE candidates to the target. false strips them so players connect over IPv4.
allow-ipv6 = false

[session]
# Seconds between session updates (minimum 20).
update-interval = 30
# Fallback texts and numbers, used when the server cannot be queried.
host-name = "Perforizon"
world-name = "Perforizon"
game-mode = "Survival"   # Survival, Creative or Adventure
players = 0
max-players = 20
# After the session is rotated (28 members of 30) hide the old one from friends.
hide-old-sessions = true
# Advertised Bedrock version and protocol. There is no default: by default both come from the
# target (GET /v1/join answers "version" and "protocol"; Geyser reports what it accepts).
# Set BOTH when the target may be down at start or reports nothing:
# minecraft-version = "1.26.10"
# protocol = 2225
# Prefer the version and protocol the target reports over the two values above.
use-target-version = true

[friends]
# Accept incoming friend requests (and follow back).
auto-friend = true
# Send a game invite to every newly added friend.
initial-invite = true
# Seconds between pending friend request checks (minimum 20).
update-interval = 60
# Remove friends not seen for expiry-days. Needs join sightings, which the relay does not record (it cannot
# verify the player identity in an offer), so keep this off.
expiry-enabled = false
expiry-days = 15
expiry-check = 1800
"#;

impl Config {
    pub fn parse(s: &str) -> Result<Config, String> {
        let mut c: Config = toml::from_str(s).map_err(|e| e.to_string())?;
        c.session.update_interval = c.session.update_interval.max(20);
        c.friends.update_interval = c.friends.update_interval.max(20);
        c.friends.expiry_check = c.friends.expiry_check.max(60);
        if !["Survival", "Creative", "Adventure"].contains(&c.session.game_mode.as_str()) {
            return Err(format!(
                "session.game-mode must be Survival, Creative or Adventure, got {:?}",
                c.session.game_mode
            ));
        }
        if c.target.port == 0 {
            return Err("target.port must not be 0".into());
        }
        if c.target.host.trim().is_empty() {
            return Err("target.host must not be empty".into());
        }
        let s = &c.session;
        match (&s.minecraft_version, s.protocol) {
            (Some(v), _) if v.trim().is_empty() => {
                return Err("session.minecraft-version must not be empty; remove the key to read it from the target".into())
            }
            (Some(_), None) | (None, Some(_)) => {
                return Err("session.minecraft-version and session.protocol must be set together (or both left out to read them from the target)".into())
            }
            (None, None) if !s.use_target_version || !c.target.query => {
                return Err("session.minecraft-version and session.protocol are required when session.use-target-version or target.query is false: there is no built-in default, and the target is not asked for them. Set both, for example minecraft-version = \"1.26.10\" and protocol = 2225 for the Bedrock version your Geyser accepts".into())
            }
            _ => {}
        }
        Ok(c)
    }

    /// Loads the file, writing the documented default file first when it does not exist.
    pub fn load_or_create(path: &Path) -> Result<Config, String> {
        match std::fs::read_to_string(path) {
            Ok(s) => Config::parse(&s).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                std::fs::write(path, DEFAULT_TOML)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(Config::default())
            }
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_parses_to_defaults() {
        assert_eq!(Config::parse(DEFAULT_TOML).unwrap(), Config::default());
    }

    #[test]
    fn empty_file_is_all_defaults_and_minimums_clamp() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        let c = Config::parse("[session]\nupdate-interval = 1\n[friends]\nupdate-interval = 5")
            .unwrap();
        assert_eq!(
            (c.session.update_interval, c.friends.update_interval),
            (20, 20)
        );
    }

    #[test]
    fn invalid_values_are_rejected() {
        assert!(Config::parse("[session]\ngame-mode = \"Hardcore\"").is_err());
        assert!(Config::parse("[target]\nport = 0").is_err());
        assert!(Config::parse("[target]\nhost = \"\"").is_err());
        assert!(Config::parse("not toml =").is_err());
    }

    #[test]
    fn version_keys_are_validated_with_an_explanation() {
        let e = Config::parse("[session]\nminecraft-version = \"1.2.3\"").unwrap_err();
        assert!(e.contains("set together"), "{e}");
        let e = Config::parse("[session]\nprotocol = 5").unwrap_err();
        assert!(e.contains("set together"), "{e}");
        let e = Config::parse("[session]\nuse-target-version = false").unwrap_err();
        assert!(
            e.contains("no built-in default") && e.contains("minecraft-version"),
            "{e}"
        );
        assert!(Config::parse("[target]\nquery = false").is_err());
        assert!(Config::parse("[session]\nminecraft-version = \" \"\nprotocol = 1").is_err());
        let c = Config::parse(
            "[target]\nquery = false\n[session]\nminecraft-version = \"1.2.3\"\nprotocol = 9",
        )
        .unwrap();
        assert_eq!(
            (c.session.minecraft_version.as_deref(), c.session.protocol),
            (Some("1.2.3"), Some(9))
        );
    }

    #[test]
    fn old_address_key_still_means_host() {
        assert_eq!(
            Config::parse("[target]\naddress = \"10.0.0.2\"")
                .unwrap()
                .target
                .host,
            "10.0.0.2"
        );
        assert!(!Config::default().target.https && !Config::default().signaling.allow_ipv6);
    }

    #[test]
    fn load_or_create_writes_the_default_file() {
        let dir = std::env::temp_dir().join(format!("pxb-cfg-{}", std::process::id()));
        let f = dir.join("config.toml");
        assert_eq!(Config::load_or_create(&f).unwrap(), Config::default());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), DEFAULT_TOML);
        let _ = std::fs::remove_dir_all(dir);
    }
}
