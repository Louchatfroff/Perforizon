use horizon_bedrock::{
    Bridge,
    floodgate::{self, BedrockData, FloodgateKey},
    identity,
};
use horizon_protocol::packets::{handshake, login};
use std::{
    net::SocketAddr,
    sync::{Arc, RwLock, Weak},
};

const MAX_HOST: usize = 4096;

struct Gate {
    key: FloodgateKey,
    prefix: String,
    bridge: Weak<Bridge>,
}

static GATE: RwLock<Option<Gate>> = RwLock::new(None);

pub fn install(bridge: &Arc<Bridge>) -> bool {
    let Ok(key) = bridge.floodgate_key() else {
        return false;
    };
    let gate = Gate {
        key,
        prefix: bridge.config().name_prefix.clone(),
        bridge: Arc::downgrade(bridge),
    };
    *GATE.write().unwrap_or_else(|e| e.into_inner()) = Some(gate);
    true
}

pub fn clear() {
    *GATE.write().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn ping(uuid: u128, name: &str, ms: i32) {
    if !identity::is_floodgate_uuid(uuid) {
        return;
    }
    let guard = GATE.read().unwrap_or_else(|e| e.into_inner());
    if let Some(bridge) = guard.as_ref().and_then(|g| g.bridge.upgrade()) {
        bridge.set_player_ping(name, ms.max(0) as u32);
    }
}

pub struct Login {
    pub uuid: u128,
    pub name: String,
    pub ip: Option<std::net::IpAddr>,
    data: BedrockData,
    bridge: Weak<Bridge>,
}

const SKIN_API: &str = "https://api.geysermc.org/v2/skin/";

const SKIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

fn parse_skin(body: &str) -> Option<login::Property> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let value = v.get("value")?.as_str().filter(|s| !s.is_empty())?;
    let signature = v
        .get("signature")
        .and_then(|s| s.as_str())
        .filter(|s| !s.is_empty() && s.len() <= 1024);
    Some(login::Property {
        name: "textures".into(),
        value: value.to_string(),
        signature: signature.map(str::to_string),
    })
}

fn fetch_skin(xuid: &str) -> Option<login::Property> {
    if xuid.is_empty() || !xuid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let body = ureq::AgentBuilder::new()
        .timeout(SKIN_TIMEOUT)
        .build()
        .get(&format!("{SKIN_API}{xuid}"))
        .call()
        .ok()?
        .into_string()
        .ok()?;
    parse_skin(&body)
}

impl Login {
    pub fn skin(&self) -> Vec<login::Property> {
        fetch_skin(&self.data.xuid).into_iter().collect()
    }

    pub fn admitted(&self) {
        if let Some(bridge) = self.bridge.upgrade() {
            let _ = bridge.register_floodgate_player(&self.data);
        }
    }
}

pub fn wide_handshake(
    id: i32,
    payload: &[u8],
    peer: SocketAddr,
) -> Option<(handshake::Intention, Login)> {
    if !peer.ip().is_loopback() {
        return None;
    }
    let guard = GATE.read().unwrap_or_else(|e| e.into_inner());
    let gate = guard.as_ref()?;
    let mut intention = handshake::decode_intention(id, payload, MAX_HOST).ok()?;
    let shake = floodgate::decode_handshake(&gate.key, &intention.host).ok()??;
    let uuid = identity::xuid_to_uuid_bits(&shake.player.xuid).ok()?;
    let name = identity::java_username(&shake.player.username, &gate.prefix).ok()?;
    intention.host = shake.remainder.chars().take(255).collect();
    Some((
        intention,
        Login {
            uuid,
            name,
            ip: shake.player.ip.parse().ok(),
            data: shake.player,
            bridge: gate.bridge.clone(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_bedrock::{Config, NoCallbacks};
    use horizon_protocol::buf::Writer;
    use std::sync::Mutex;

    static SERIAL: Mutex<()> = Mutex::new(());

    fn data() -> BedrockData {
        BedrockData {
            version: "1.2.3".into(),
            username: "Steve Jobs".into(),
            xuid: "2535428693106128".into(),
            device_os: 7,
            language_code: "en_US".into(),
            ui_profile: 1,
            input_mode: 2,
            ip: "203.0.113.9".into(),
            linked_player: None,
            from_proxy: false,
            subscribe_id: 0,
            verify_code: "v".repeat(300),
        }
    }

    fn packet(host: &str) -> Vec<u8> {
        let mut w = Writer::new();
        w.varint(777);
        w.string(host);
        w.u16(25565);
        w.varint(handshake::LOGIN);
        w.data
    }

    fn setup(dir: &std::path::Path) -> (Arc<Bridge>, FloodgateKey) {
        let config = Config {
            enabled: true,
            data_dir: dir.to_path_buf(),
            ..Config::default()
        };
        let bridge = Arc::new(Bridge::new(config, Arc::new(NoCallbacks)));
        assert!(install(&bridge));
        let key = bridge.floodgate_key().unwrap();
        (bridge, key)
    }

    #[test]
    fn the_skin_api_answer_becomes_a_textures_property() {
        let body = r#"{"hash":"h","is_steve":false,"value":"e30=","signature":"c2ln"}"#;
        let p = parse_skin(body).unwrap();
        assert_eq!(p.name, "textures");
        assert_eq!(p.value, "e30=");
        assert_eq!(p.signature.as_deref(), Some("c2ln"));
        let unsigned = parse_skin(r#"{"value":"e30="}"#).unwrap();
        assert_eq!(unsigned.signature, None);
        assert!(parse_skin(r#"{"message":"not found"}"#).is_none());
        assert!(parse_skin("not json").is_none());
        assert!(fetch_skin("12/../x").is_none());
        assert!(fetch_skin("").is_none());
    }

    #[test]
    fn a_floodgate_handshake_over_255_chars_gives_the_bedrock_identity() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("hz-bedrock-login-{}", std::process::id()));
        let (bridge, key) = setup(&dir);
        let blob = floodgate::encode(&key, &[7u8; 12], &data()).unwrap();
        let host = format!("127.0.0.1\0{blob}");
        assert!(host.len() > 255);
        let loopback: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let (intention, login) = wide_handshake(0, &packet(&host), loopback).unwrap();
        assert_eq!(intention.host, "127.0.0.1");
        assert_eq!(intention.intent, handshake::LOGIN);
        assert_eq!(login.uuid, 2535428693106128);
        assert_eq!(login.name, ".Steve_Jobs");
        assert_eq!(login.ip, Some("203.0.113.9".parse().unwrap()));
        login.admitted();
        assert_eq!(bridge.players()[0].java_name, ".Steve_Jobs");
        let remote: SocketAddr = "192.0.2.1:50000".parse().unwrap();
        assert!(wide_handshake(0, &packet(&host), remote).is_none());
        let other = FloodgateKey::from_bytes(&[9u8; 16]).unwrap();
        let forged = floodgate::encode(&other, &[7u8; 12], &data()).unwrap();
        assert!(wide_handshake(0, &packet(&format!("h\0{forged}")), loopback).is_none());
        clear();
        assert!(wide_handshake(0, &packet(&host), loopback).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
