// Original code, no upstream counterpart (MCXboxBroadcast pings through NetherNet HTTP signaling).
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
//! RakNet unconnected ping/pong, used to read the target server's MOTD, players and version.
//! Part of perforizon-xbox-broadcast, GPL-3.0-only.
//!
//! Upstream MCXboxBroadcast probes over NetherNet HTTP signaling instead; the Horizon server
//! speaks RakNet, so this is the info source requested by the owner.

use std::net::{ToSocketAddrs, UdpSocket};
use std::time::Duration;

const MAGIC: [u8; 16] = [
    0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe, 0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78,
];
const ID_PING: u8 = 0x01;
const ID_PONG: u8 = 0x1c;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServerInfo {
    pub motd: String,
    pub protocol: u32,
    pub version: String,
    pub players: u32,
    pub max_players: u32,
    pub level_name: String,
    pub game_mode: String,
}

pub trait Pinger: Send + Sync {
    fn ping(&self, host: &str, port: u16, timeout: Duration) -> Result<ServerInfo, String>;
}

pub fn build_ping(time_ms: u64, client_guid: u64) -> Vec<u8> {
    let mut p = vec![ID_PING];
    p.extend_from_slice(&time_ms.to_be_bytes());
    p.extend_from_slice(&MAGIC);
    p.extend_from_slice(&client_guid.to_be_bytes());
    p
}

/// Parses an unconnected pong: `MCPE;motd;protocol;version;players;max;guid;level;gamemode;...`.
pub fn parse_pong(b: &[u8]) -> Result<ServerInfo, String> {
    if b.len() < 35 || b[0] != ID_PONG {
        return Err("not an unconnected pong".into());
    }
    if b[17..33] != MAGIC {
        return Err("bad RakNet magic".into());
    }
    let len = u16::from_be_bytes([b[33], b[34]]) as usize;
    let s = b.get(35..35 + len).ok_or("truncated pong string")?;
    let s = String::from_utf8_lossy(s);
    let f: Vec<&str> = s.split(';').collect();
    if f.len() < 6 || (f[0] != "MCPE" && f[0] != "MCEE") {
        return Err("unexpected server id string".into());
    }
    let num = |i: usize| f.get(i).and_then(|x| x.parse::<u32>().ok());
    Ok(ServerInfo {
        motd: f[1].to_string(),
        protocol: num(2).ok_or("bad protocol")?,
        version: f[3].to_string(),
        players: num(4).ok_or("bad player count")?,
        max_players: num(5).ok_or("bad max players")?,
        level_name: f.get(7).unwrap_or(&"").to_string(),
        game_mode: f.get(8).unwrap_or(&"").to_string(),
    })
}

pub struct UdpPinger;

impl Pinger for UdpPinger {
    fn ping(&self, host: &str, port: u16, timeout: Duration) -> Result<ServerInfo, String> {
        let addr = (host, port)
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or("address did not resolve")?;
        let sock = UdpSocket::bind(if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })
        .map_err(|e| e.to_string())?;
        sock.set_read_timeout(Some(timeout))
            .map_err(|e| e.to_string())?;
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        sock.send_to(&build_ping(t, rand::random()), addr)
            .map_err(|e| e.to_string())?;
        let mut buf = [0u8; 2048];
        let (n, _) = sock
            .recv_from(&mut buf)
            .map_err(|e| format!("no pong: {e}"))?;
        parse_pong(&buf[..n])
    }
}

#[cfg(test)]
pub struct FakePinger(pub std::sync::Mutex<Result<ServerInfo, String>>);

#[cfg(test)]
impl Pinger for FakePinger {
    fn ping(&self, _: &str, _: u16, _: Duration) -> Result<ServerInfo, String> {
        self.0.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pong(s: &str) -> Vec<u8> {
        let mut p = vec![ID_PONG];
        p.extend_from_slice(&7u64.to_be_bytes());
        p.extend_from_slice(&99u64.to_be_bytes());
        p.extend_from_slice(&MAGIC);
        p.extend_from_slice(&(s.len() as u16).to_be_bytes());
        p.extend_from_slice(s.as_bytes());
        p
    }

    #[test]
    fn ping_packet_layout() {
        let p = build_ping(5, 6);
        assert_eq!(p.len(), 33);
        assert_eq!(p[0], 0x01);
        assert_eq!(&p[9..25], &MAGIC);
    }

    #[test]
    fn parses_bedrock_pong() {
        let i = parse_pong(&pong(
            "MCPE;Perforizon MOTD;800;1.21.80;3;40;1234567;My World;Creative;1;19132;19133;",
        ))
        .unwrap();
        assert_eq!(
            i,
            ServerInfo {
                motd: "Perforizon MOTD".into(),
                protocol: 800,
                version: "1.21.80".into(),
                players: 3,
                max_players: 40,
                level_name: "My World".into(),
                game_mode: "Creative".into()
            }
        );
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_pong(&[]).is_err());
        assert!(parse_pong(&pong("HTTP;x")).is_err());
        let mut p = pong("MCPE;a;1;v;1;2");
        p[20] ^= 1;
        assert!(parse_pong(&p).is_err());
        let mut t = pong("MCPE;a;1;v;1;2;g");
        t.truncate(40);
        assert!(parse_pong(&t).is_err());
    }

    #[test]
    fn udp_roundtrip_against_a_local_fake_server() {
        let srv = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = srv.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let mut b = [0u8; 64];
            let (n, from) = srv.recv_from(&mut b).unwrap();
            assert_eq!(b[0], 0x01);
            assert_eq!(n, 33);
            srv.send_to(&pong("MCPE;Local;800;1.21.80;1;10;1;W;Survival"), from)
                .unwrap();
        });
        let i = UdpPinger
            .ping("127.0.0.1", port, Duration::from_secs(2))
            .unwrap();
        assert_eq!(i.motd, "Local");
        h.join().unwrap();
    }
}
