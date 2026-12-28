use crate::gcm::{self, GcmError};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::path::Path;

pub const IDENTIFIER: &str = "^Floodgate^";
pub const SUPPORTED_VERSION: i32 = 0;
pub const VERSION_BASE: u8 = 0x3E;
pub const IV_SEPARATOR: char = '!';
pub const EXPECTED_FIELDS: usize = 12;
pub const KEY_LEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FloodgateError {
    NotFloodgate,
    UnsupportedVersion(i32),
    BadKeyLength(usize),
    BadFormat(&'static str),
    BadBase64,
    Decrypt(GcmError),
    BadFieldCount(usize),
    BadField(&'static str),
    KeyIo(String),
}

impl std::fmt::Display for FloodgateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FloodgateError::NotFloodgate => f.write_str("the data is not Floodgate data"),
            FloodgateError::UnsupportedVersion(v) => {
                write!(f, "unsupported Floodgate data version {v}")
            }
            FloodgateError::BadKeyLength(n) => {
                write!(f, "a Floodgate key is {KEY_LEN} bytes, got {n}")
            }
            FloodgateError::BadFormat(m) => write!(f, "malformed Floodgate data: {m}"),
            FloodgateError::BadBase64 => f.write_str("malformed Floodgate data: bad base64"),
            FloodgateError::Decrypt(e) => write!(f, "cannot decrypt Floodgate data: {e}"),
            FloodgateError::BadFieldCount(n) => {
                write!(f, "expected {EXPECTED_FIELDS} fields, got {n}")
            }
            FloodgateError::BadField(n) => write!(f, "field {n} is not a number"),
            FloodgateError::KeyIo(m) => write!(f, "cannot read the key file: {m}"),
        }
    }
}

impl std::error::Error for FloodgateError {}

#[derive(Clone, PartialEq, Eq)]
pub struct FloodgateKey([u8; KEY_LEN]);

impl std::fmt::Debug for FloodgateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FloodgateKey(..)")
    }
}

impl FloodgateKey {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FloodgateError> {
        let arr: [u8; KEY_LEN] = bytes
            .try_into()
            .map_err(|_| FloodgateError::BadKeyLength(bytes.len()))?;
        Ok(FloodgateKey(arr))
    }

    pub fn from_file(path: &Path) -> Result<Self, FloodgateError> {
        let bytes = std::fs::read(path).map_err(|e| FloodgateError::KeyIo(e.to_string()))?;
        Self::from_bytes(&bytes)
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BedrockData {
    pub version: String,
    pub username: String,
    pub xuid: String,
    pub device_os: i32,
    pub language_code: String,
    pub ui_profile: i32,
    pub input_mode: i32,
    pub ip: String,
    pub linked_player: Option<String>,
    pub from_proxy: bool,
    pub subscribe_id: i32,
    pub verify_code: String,
}

impl BedrockData {
    pub fn to_wire(&self) -> String {
        [
            self.version.clone(),
            self.username.clone(),
            self.xuid.clone(),
            self.device_os.to_string(),
            self.language_code.clone(),
            self.ui_profile.to_string(),
            self.input_mode.to_string(),
            self.ip.clone(),
            self.linked_player.clone().unwrap_or_else(|| "null".into()),
            if self.from_proxy { "1" } else { "0" }.to_string(),
            self.subscribe_id.to_string(),
            self.verify_code.clone(),
        ]
        .join("\0")
    }

    pub fn from_wire(text: &str) -> Result<Self, FloodgateError> {
        let mut parts: Vec<&str> = text.split('\0').collect();
        while parts.last() == Some(&"") {
            parts.pop();
        }
        if parts.len() != EXPECTED_FIELDS {
            return Err(FloodgateError::BadFieldCount(parts.len()));
        }
        let int = |i: usize, name: &'static str| {
            parts[i]
                .parse::<i32>()
                .map_err(|_| FloodgateError::BadField(name))
        };
        Ok(BedrockData {
            version: parts[0].to_string(),
            username: parts[1].to_string(),
            xuid: parts[2].to_string(),
            device_os: int(3, "device_os")?,
            language_code: parts[4].to_string(),
            ui_profile: int(5, "ui_profile")?,
            input_mode: int(6, "input_mode")?,
            ip: parts[7].to_string(),
            linked_player: (parts[8] != "null").then(|| parts[8].to_string()),
            from_proxy: parts[9] == "1",
            subscribe_id: int(10, "subscribe_id")?,
            verify_code: parts[11].to_string(),
        })
    }
}

pub fn data_version(value: &str) -> Option<i32> {
    let header_len = IDENTIFIER.len() + 1;
    if value.len() <= header_len || !value.starts_with(IDENTIFIER) {
        return None;
    }
    let c = value.as_bytes()[IDENTIFIER.len()];
    Some(i32::from(c) - i32::from(VERSION_BASE))
}

pub struct SplitHostname {
    pub floodgate_data: Option<String>,
    pub version: Option<i32>,
    pub remainder: String,
}

pub fn split_hostname(hostname: &str) -> SplitHostname {
    let mut data = None;
    let mut version = None;
    let mut rest: Vec<&str> = Vec::new();
    for item in hostname.split('\0') {
        match (data.is_none(), data_version(item)) {
            (true, Some(v)) => {
                data = Some(item.to_string());
                version = Some(v);
            }
            _ => rest.push(item),
        }
    }
    SplitHostname {
        floodgate_data: data,
        version,
        remainder: rest.join("\0"),
    }
}

pub fn decode(key: &FloodgateKey, data: &str) -> Result<BedrockData, FloodgateError> {
    let version = data_version(data).ok_or(FloodgateError::NotFloodgate)?;
    if version != SUPPORTED_VERSION {
        return Err(FloodgateError::UnsupportedVersion(version));
    }
    let body = &data[IDENTIFIER.len() + 1..];
    let (iv_b64, ct_b64) = body
        .split_once(IV_SEPARATOR)
        .ok_or(FloodgateError::BadFormat("missing IV separator"))?;
    let iv = STANDARD
        .decode(iv_b64)
        .map_err(|_| FloodgateError::BadBase64)?;
    let ct = STANDARD
        .decode(ct_b64)
        .map_err(|_| FloodgateError::BadBase64)?;
    let plain = gcm::decrypt(key.as_bytes(), &iv, &ct).map_err(FloodgateError::Decrypt)?;
    let text = String::from_utf8(plain).map_err(|_| FloodgateError::BadFormat("not UTF-8"))?;
    BedrockData::from_wire(&text)
}

pub fn encode(
    key: &FloodgateKey,
    iv: &[u8; gcm::IV_LEN],
    data: &BedrockData,
) -> Result<String, FloodgateError> {
    let ct = gcm::encrypt(key.as_bytes(), iv, data.to_wire().as_bytes())
        .map_err(FloodgateError::Decrypt)?;
    let version_char = char::from(VERSION_BASE + SUPPORTED_VERSION as u8);
    Ok(format!(
        "{IDENTIFIER}{version_char}{}{IV_SEPARATOR}{}",
        STANDARD.encode(iv),
        STANDARD.encode(ct)
    ))
}

pub struct Handshake {
    pub player: BedrockData,
    pub remainder: String,
}

pub fn decode_handshake(
    key: &FloodgateKey,
    hostname: &str,
) -> Result<Option<Handshake>, FloodgateError> {
    let split = split_hostname(hostname);
    let Some(data) = split.floodgate_data else {
        return Ok(None);
    };
    let player = decode(key, &data)?;
    Ok(Some(Handshake {
        player,
        remainder: split.remainder,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_HEX: &str = "01080f161d242b323940474e555c636a";
    const VECTOR: &str = "^Floodgate^>yMXCv7y5trOwraqn!2cSXOSBDEVWkdoYLZwTwVH+2J9A7lYp74wbflz2f0yKauubiRhXB0vNAwZBKf2L847iQfd4ngNJby30q0aVZz14jNuincsDDRKWYe+QdnhKzxpOx+spH";

    fn key() -> FloodgateKey {
        let bytes: Vec<u8> = (0..16)
            .map(|i| u8::from_str_radix(&KEY_HEX[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        FloodgateKey::from_bytes(&bytes).unwrap()
    }

    fn sample() -> BedrockData {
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
            verify_code: "abcd".into(),
        }
    }

    #[test]
    fn decodes_a_vector_made_by_an_independent_aes_gcm() {
        assert_eq!(decode(&key(), VECTOR).unwrap(), sample());
    }

    #[test]
    fn encode_matches_the_vector() {
        let iv: Vec<u8> = (0..12).map(|i| (200 - i * 3) as u8).collect();
        let iv: [u8; 12] = iv.try_into().unwrap();
        assert_eq!(encode(&key(), &iv, &sample()).unwrap(), VECTOR);
    }

    #[test]
    fn wrong_key_fails_authentication() {
        let other = FloodgateKey::from_bytes(&[9u8; 16]).unwrap();
        assert_eq!(
            decode(&other, VECTOR),
            Err(FloodgateError::Decrypt(GcmError::TagMismatch))
        );
    }

    #[test]
    fn unsupported_version_and_foreign_data() {
        let bumped = VECTOR.replacen("^Floodgate^>", "^Floodgate^?", 1);
        assert_eq!(
            decode(&key(), &bumped),
            Err(FloodgateError::UnsupportedVersion(1))
        );
        assert_eq!(
            decode(&key(), "localhost"),
            Err(FloodgateError::NotFloodgate)
        );
        assert_eq!(
            decode(&key(), "^Floodgate^>"),
            Err(FloodgateError::NotFloodgate)
        );
        assert_eq!(
            decode(&key(), "^Floodgate^>abcd"),
            Err(FloodgateError::BadFormat("missing IV separator"))
        );
    }

    #[test]
    fn hostname_is_split_like_floodgate_does() {
        let hostname = format!("play.example.com\0{VECTOR}\0FML");
        let split = split_hostname(&hostname);
        assert_eq!(split.floodgate_data.as_deref(), Some(VECTOR));
        assert_eq!(split.version, Some(0));
        assert_eq!(split.remainder, "play.example.com\0FML");
        let plain = split_hostname("play.example.com");
        assert!(plain.floodgate_data.is_none());
        assert_eq!(plain.remainder, "play.example.com");
    }

    #[test]
    fn handshake_decoding_returns_none_for_java_players() {
        assert!(decode_handshake(&key(), "localhost").unwrap().is_none());
        let hs = decode_handshake(&key(), &format!("localhost\0{VECTOR}"))
            .unwrap()
            .unwrap();
        assert_eq!(hs.player.xuid, "2535428693106128");
        assert_eq!(hs.remainder, "localhost");
    }

    #[test]
    fn wire_format_edges() {
        assert_eq!(
            BedrockData::from_wire("a\0b"),
            Err(FloodgateError::BadFieldCount(2))
        );
        let mut d = sample();
        d.linked_player = Some("Alex".into());
        d.from_proxy = true;
        assert_eq!(BedrockData::from_wire(&d.to_wire()).unwrap(), d);
        let bad = sample().to_wire().replacen("\u{0}7\u{0}", "\u{0}x\u{0}", 1);
        assert_eq!(
            BedrockData::from_wire(&bad),
            Err(FloodgateError::BadField("device_os"))
        );
    }

    #[test]
    fn key_must_be_16_bytes_and_hides_itself() {
        assert_eq!(
            FloodgateKey::from_bytes(&[0; 15]),
            Err(FloodgateError::BadKeyLength(15))
        );
        assert_eq!(format!("{:?}", key()), "FloodgateKey(..)");
    }
}
