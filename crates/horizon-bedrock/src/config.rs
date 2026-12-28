use crate::identity;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const GEYSER_CONFIG_VERSION: u32 = 12;
pub const LOOPBACK_V4: &str = "127.0.0.1";
pub const MIN_XBOX_UPDATE_INTERVAL_S: u32 = 20;
pub const KEY_FILE_NAME: &str = "key.pem";
pub const XBOX_EXE_STEM: &str = "perforizon-xbox-broadcast";
pub const XBOX_CONFIG_FILE: &str = "config.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AuthMode {
    Offline,
    #[default]
    Floodgate,
}

impl AuthMode {
    pub fn geyser_value(self) -> &'static str {
        match self {
            AuthMode::Offline => "offline",
            AuthMode::Floodgate => "floodgate",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[default]
    Nethernet,
    Both,
}

impl Transport {
    pub fn geyser_value(self) -> &'static str {
        match self {
            Transport::Both => "both",
            Transport::Nethernet => "nethernet",
        }
    }

    pub fn raknet(self) -> bool {
        self == Transport::Both
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GameMode {
    #[default]
    Survival,
    Creative,
    Adventure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    pub data_dir: PathBuf,
    pub java_path: Option<PathBuf>,
    pub geyser_jar: Option<PathBuf>,
    pub xbox_exe: Option<PathBuf>,
    pub jvm_max_memory_mb: u32,
    pub java_port: u16,
    pub bedrock_bind: String,
    pub bedrock_port: u16,
    pub transport: Transport,
    pub webrtc_port: u16,
    pub advertise_addresses: Vec<String>,
    pub assisted_joins: bool,
    pub auth: AuthMode,
    pub name_prefix: String,
    pub max_players: u32,
    pub server_name: String,
    pub motd: String,
    pub command_suggestions: bool,
    pub show_coordinates: bool,
    pub forward_player_ping: bool,
    pub debug: bool,
    pub xbox_enabled: bool,
    pub xbox_host_name: String,
    pub xbox_world_name: String,
    pub xbox_game_mode: GameMode,
    pub xbox_minecraft_version: Option<String>,
    pub xbox_protocol: Option<u32>,
    pub xbox_update_interval_s: u32,
    pub xbox_auto_friend: bool,
    pub xbox_friend_expiry_days: Option<u32>,
    pub seal_xbox_cache: bool,
    pub max_restarts: u32,
    pub backoff_initial_ms: u64,
    pub backoff_max_ms: u64,
    pub stable_after_ms: u64,
    pub stop_timeout_ms: u64,
    pub log_capacity: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: false,
            data_dir: PathBuf::from("bedrock-bridge"),
            java_path: None,
            geyser_jar: None,
            xbox_exe: None,
            jvm_max_memory_mb: 512,
            java_port: 25565,
            bedrock_bind: "0.0.0.0".into(),
            bedrock_port: 19132,
            transport: Transport::Nethernet,
            webrtc_port: 0,
            advertise_addresses: Vec::new(),
            assisted_joins: false,
            auth: AuthMode::Floodgate,
            name_prefix: ".".into(),
            max_players: 20,
            server_name: "Horizon".into(),
            motd: "Horizon world".into(),
            command_suggestions: true,
            show_coordinates: true,
            forward_player_ping: true,
            debug: false,
            xbox_enabled: true,
            xbox_host_name: "Horizon".into(),
            xbox_world_name: "Horizon world".into(),
            xbox_game_mode: GameMode::Survival,
            xbox_minecraft_version: None,
            xbox_protocol: None,
            xbox_update_interval_s: 30,
            xbox_auto_friend: true,
            xbox_friend_expiry_days: None,
            seal_xbox_cache: true,
            max_restarts: 5,
            backoff_initial_ms: 2_000,
            backoff_max_ms: 60_000,
            stable_after_ms: 120_000,
            stop_timeout_ms: 5_000,
            log_capacity: 500,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigIssue {
    pub field: &'static str,
    pub message: String,
}

impl Config {
    pub fn geyser_dir(&self) -> PathBuf {
        self.data_dir.join("geyser")
    }

    pub fn xbox_dir(&self) -> PathBuf {
        self.data_dir.join("xbox")
    }

    pub fn jar_cache_dir(&self) -> PathBuf {
        self.data_dir.join("jars")
    }

    pub fn floodgate_key_path(&self) -> PathBuf {
        self.data_dir.join(KEY_FILE_NAME)
    }

    pub fn signaling_target(&self) -> (String, u16) {
        let host = match self.bedrock_bind.parse::<std::net::IpAddr>() {
            Ok(ip) if !ip.is_unspecified() => self.bedrock_bind.clone(),
            _ => LOOPBACK_V4.to_string(),
        };
        (host, self.bedrock_port)
    }

    pub fn validate(&self) -> Result<(), Vec<ConfigIssue>> {
        let mut issues = Vec::new();
        let mut bad = |field: &'static str, message: &str| {
            issues.push(ConfigIssue {
                field,
                message: message.to_string(),
            })
        };
        if self.java_port == 0 {
            bad("java_port", "must be between 1 and 65535");
        }
        if self.bedrock_port == 0 {
            bad("bedrock_port", "must be between 1 and 65535");
        }
        match self.bedrock_bind.parse::<std::net::IpAddr>() {
            Err(_) => bad("bedrock_bind", "must be an IP address such as 0.0.0.0"),
            Ok(ip) if ip.is_loopback() => bad(
                "bedrock_bind",
                "NetherNet cannot work on a loopback address, use 0.0.0.0 or the LAN address",
            ),
            Ok(_) => {}
        }
        if self.transport.raknet()
            && (self.webrtc_port == 0 || self.webrtc_port == self.bedrock_port)
        {
            bad(
                "webrtc_port",
                "with RakNet kept, NetherNet needs its own UDP port different from bedrock_port",
            );
        }
        if self
            .advertise_addresses
            .iter()
            .any(|a| a.trim().is_empty() || a.trim().contains(char::is_whitespace))
        {
            bad(
                "advertise_addresses",
                "entries must be a host or host:port without spaces",
            );
        }
        if let Err(e) = identity::check_prefix(&self.name_prefix) {
            bad("name_prefix", &e.to_string());
        }
        if self.max_players == 0 || self.max_players > 10_000 {
            bad("max_players", "must be between 1 and 10000");
        }
        if !(128..=16_384).contains(&self.jvm_max_memory_mb) {
            bad("jvm_max_memory_mb", "must be between 128 and 16384");
        }
        if self.xbox_update_interval_s < MIN_XBOX_UPDATE_INTERVAL_S {
            bad(
                "xbox_update_interval_s",
                "Xbox rate limits forbid anything below 20 seconds",
            );
        }
        if self.xbox_friend_expiry_days == Some(0) {
            bad("xbox_friend_expiry_days", "must be at least 1 day or unset");
        }
        if self.xbox_protocol == Some(0) {
            bad("xbox_protocol", "must be above 0 or unset");
        }
        if self.backoff_initial_ms == 0 || self.backoff_max_ms < self.backoff_initial_ms {
            bad(
                "backoff_max_ms",
                "must be at least backoff_initial_ms, which must be above 0",
            );
        }
        if self.log_capacity == 0 || self.log_capacity > 100_000 {
            bad("log_capacity", "must be between 1 and 100000");
        }
        if self.data_dir.as_os_str().is_empty() {
            bad("data_dir", "must not be empty");
        }
        if self.auth == AuthMode::Offline && self.name_prefix.is_empty() {
            bad(
                "name_prefix",
                "offline mode cannot tell Bedrock and Java players apart without a prefix",
            );
        }
        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }

    pub fn geyser_config_yaml(&self) -> String {
        let q = yaml_str;
        let key = self.floodgate_key_path();
        let mut y = String::new();
        let mut line = |s: String| {
            y.push_str(&s);
            y.push('\n');
        };
        line("bedrock:".into());
        line(format!("  address: {}", q(&self.bedrock_bind)));
        line(format!("  port: {}", self.bedrock_port));
        if self.webrtc_port != 0 {
            line(format!("  webrtc-port: {}", self.webrtc_port));
        }
        line(format!("  transport: {}", q(self.transport.geyser_value())));
        line("  signaling:".into());
        let mode = if self.assisted_joins {
            "hybrid"
        } else {
            "builtin"
        };
        line(format!("    mode: {}", q(mode)));
        if !self.advertise_addresses.is_empty() {
            line("    advertise-addresses:".into());
            for a in &self.advertise_addresses {
                line(format!("      - {}", q(a.trim())));
            }
        }
        line("java:".into());
        line(format!("  address: {}", q(LOOPBACK_V4)));
        line(format!("  port: {}", self.java_port));
        line(format!("  auth-type: {}", q(self.auth.geyser_value())));
        line("  forward-hostname: false".into());
        line("motd:".into());
        line(format!("  primary-motd: {}", q(&self.motd)));
        line(format!("  secondary-motd: {}", q(&self.server_name)));
        line("  passthrough-motd: false".into());
        line(format!("  max-players: {}", self.max_players));
        line("  passthrough-player-counts: false".into());
        line("gameplay:".into());
        line(format!("  server-name: {}", q(&self.server_name)));
        line(format!(
            "  command-suggestions: {}",
            self.command_suggestions
        ));
        line(format!("  show-coordinates: {}", self.show_coordinates));
        line(format!(
            "  forward-player-ping: {}",
            self.forward_player_ping
        ));
        line("advanced:".into());
        line(format!(
            "  floodgate-key-file: {}",
            q(&key.to_string_lossy())
        ));
        line("  nxs:".into());
        line(format!("    assisted-joins: {}", self.assisted_joins));
        line("enable-metrics: false".into());
        line("log-player-ip-addresses: false".into());
        line(format!("debug-mode: {}", self.debug));
        line(format!("config-version: {GEYSER_CONFIG_VERSION}"));
        y
    }

    pub fn xbox_config_toml(&self) -> String {
        let q = yaml_str;
        let (host, port) = self.signaling_target();
        let mut t = String::new();
        let mut line = |s: String| {
            t.push_str(&s);
            t.push('\n');
        };
        line(format!("debug = {}", self.debug));
        line("[target]".into());
        line(format!("host = {}", q(&host)));
        line(format!("port = {port}"));
        line("query = true".into());
        line("[session]".into());
        line(format!("update-interval = {}", self.xbox_update_interval_s));
        line(format!("host-name = {}", q(&self.xbox_host_name)));
        line(format!("world-name = {}", q(&self.xbox_world_name)));
        line(format!(
            "game-mode = {}",
            q(&format!("{:?}", self.xbox_game_mode))
        ));
        line("players = 0".into());
        line(format!("max-players = {}", self.max_players));
        line("hide-old-sessions = true".into());
        if let Some(v) = &self.xbox_minecraft_version {
            line(format!("minecraft-version = {}", q(v)));
        }
        if let Some(p) = self.xbox_protocol {
            line(format!("protocol = {p}"));
        }
        line("[friends]".into());
        line(format!("auto-friend = {}", self.xbox_auto_friend));
        line("initial-invite = true".into());
        line(format!(
            "update-interval = {}",
            self.xbox_update_interval_s.max(60)
        ));
        line(format!(
            "expiry-enabled = {}",
            self.xbox_friend_expiry_days.is_some()
        ));
        line(format!(
            "expiry-days = {}",
            self.xbox_friend_expiry_days.unwrap_or(15)
        ));
        t
    }
}

pub fn yaml_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_off_nethernet_and_loopback_to_java() {
        let c = Config::default();
        assert!(!c.enabled);
        assert_eq!(c.bedrock_port, 19132);
        assert_eq!(c.transport, Transport::Nethernet);
        assert_eq!(c.name_prefix, ".");
        assert_eq!(c.auth, AuthMode::Floodgate);
        assert!(c.validate().is_ok());
        let yaml = c.geyser_config_yaml();
        assert!(yaml.contains(
            "java:\n  address: \"127.0.0.1\"\n  port: 25565\n  auth-type: \"floodgate\""
        ));
        assert!(yaml.contains("  transport: \"nethernet\"\n  signaling:\n    mode: \"builtin\"\n"));
        assert!(!yaml.contains("webrtc-port") && !yaml.contains("advertise-addresses"));
    }

    #[test]
    fn validation_collects_every_problem() {
        let c = Config {
            java_port: 0,
            bedrock_bind: "nope".into(),
            name_prefix: "a b".into(),
            xbox_update_interval_s: 19,
            max_players: 0,
            jvm_max_memory_mb: 10,
            backoff_initial_ms: 10,
            backoff_max_ms: 5,
            log_capacity: 0,
            xbox_friend_expiry_days: Some(0),
            xbox_protocol: Some(0),
            advertise_addresses: vec!["bad address".into()],
            ..Config::default()
        };
        let fields: Vec<_> = c.validate().unwrap_err().iter().map(|i| i.field).collect();
        for f in [
            "java_port",
            "bedrock_bind",
            "name_prefix",
            "xbox_update_interval_s",
            "max_players",
            "jvm_max_memory_mb",
            "backoff_max_ms",
            "log_capacity",
            "xbox_friend_expiry_days",
            "xbox_protocol",
            "advertise_addresses",
        ] {
            assert!(fields.contains(&f), "{f} missing from {fields:?}");
        }
    }

    #[test]
    fn offline_needs_a_prefix() {
        let c = Config {
            auth: AuthMode::Offline,
            name_prefix: String::new(),
            ..Config::default()
        };
        assert_eq!(c.validate().unwrap_err()[0].field, "name_prefix");
    }

    #[test]
    fn nethernet_refuses_a_loopback_bind_and_raknet_needs_its_own_udp_port() {
        let loopback = Config {
            bedrock_bind: "127.0.0.1".into(),
            ..Config::default()
        };
        assert_eq!(loopback.validate().unwrap_err()[0].field, "bedrock_bind");
        let both = Config {
            transport: Transport::Both,
            ..Config::default()
        };
        assert_eq!(both.validate().unwrap_err()[0].field, "webrtc_port");
        let same = Config {
            webrtc_port: 19132,
            ..both.clone()
        };
        assert!(same.validate().is_err());
        let ok = Config {
            webrtc_port: 19133,
            ..both
        };
        assert!(ok.validate().is_ok());
    }

    #[test]
    fn geyser_yaml_has_the_v12_keys_geyser_reads() {
        let c = Config {
            server_name: "My \"world\"".into(),
            transport: Transport::Both,
            webrtc_port: 19133,
            advertise_addresses: vec![" play.example.com:19133 ".into(), "198.51.100.1".into()],
            assisted_joins: true,
            debug: true,
            ..Config::default()
        };
        let y = c.geyser_config_yaml();
        for expected in [
            "bedrock:\n  address: \"0.0.0.0\"\n  port: 19132\n  webrtc-port: 19133\n  transport: \"both\"\n",
            "  signaling:\n    mode: \"hybrid\"\n    advertise-addresses:\n      - \"play.example.com:19133\"\n      - \"198.51.100.1\"\n",
            "  server-name: \"My \\\"world\\\"\"\n",
            "    assisted-joins: true\n",
            "enable-metrics: false\nlog-player-ip-addresses: false\n",
            "debug-mode: true\n",
            "config-version: 12\n",
            "  forward-hostname: false\n",
        ] {
            assert!(y.contains(expected), "missing {expected:?} in\n{y}");
        }
        assert!(y.contains("floodgate-key-file: \""));
        assert!(
            Config::default()
                .geyser_config_yaml()
                .contains("mode: \"builtin\"")
        );
    }

    #[test]
    fn broadcaster_toml_points_the_relay_at_geysers_signaling() {
        let c = Config {
            bedrock_port: 19200,
            xbox_game_mode: GameMode::Creative,
            xbox_friend_expiry_days: None,
            xbox_minecraft_version: Some("26.50".into()),
            xbox_protocol: Some(975),
            xbox_host_name: "Al \"ice\"".into(),
            ..Config::default()
        };
        let t = c.xbox_config_toml();
        for expected in [
            "[target]\nhost = \"127.0.0.1\"\nport = 19200\nquery = true\n",
            "game-mode = \"Creative\"\n",
            "host-name = \"Al \\\"ice\\\"\"\n",
            "minecraft-version = \"26.50\"\nprotocol = 975\n",
            "expiry-enabled = false\n",
            "[session]\nupdate-interval = 30\n",
            "[friends]\nauto-friend = true\n",
        ] {
            assert!(t.contains(expected), "missing {expected:?} in\n{t}");
        }
        assert!(!Config::default().xbox_config_toml().contains("protocol"));
    }

    #[test]
    fn signaling_target_follows_a_specific_bind_address() {
        let mut c = Config::default();
        assert_eq!(c.signaling_target(), ("127.0.0.1".to_string(), 19132));
        c.bedrock_bind = "192.168.1.20".into();
        c.bedrock_port = 19140;
        assert_eq!(c.signaling_target(), ("192.168.1.20".to_string(), 19140));
    }

    #[test]
    fn config_roundtrips_through_json_and_accepts_partial_input() {
        let c = Config::default();
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        let partial: Config =
            serde_json::from_str(r#"{"enabled":true,"bedrock_port":20000}"#).unwrap();
        assert!(partial.enabled);
        assert_eq!(partial.bedrock_port, 20000);
        assert_eq!(partial.java_port, 25565);
    }
}
