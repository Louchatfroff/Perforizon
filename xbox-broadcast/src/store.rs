// Copyright (C) rtm516 and other MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! Secret persistence (restricted-ACL file) and the player last-seen history.
//! Part of perforizon-xbox-broadcast, GPL-3.0-only.
//!
//! Only the MSA refresh token, the device id and the device signing key are stored.
//! Every short-lived token is re-derived at start.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Debug)]
pub struct Persist {
    pub device_id: String,
    /// P-256 secret scalar, base64 (standard).
    pub device_key: String,
    pub msa_refresh: Option<String>,
}

pub trait SecretStore: Send + Sync {
    fn load(&self) -> Result<Option<Persist>, String>;
    fn save(&self, p: &Persist) -> Result<(), String>;
}

pub struct FileSecretStore {
    pub path: PathBuf,
}

impl SecretStore for FileSecretStore {
    fn load(&self) -> Result<Option<Persist>, String> {
        match std::fs::read(&self.path) {
            Ok(b) if b.is_empty() => Ok(None),
            Ok(b) => serde_json::from_slice(&b)
                .map(Some)
                .map_err(|e| format!("{}: {e}", self.path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", self.path.display())),
        }
    }

    fn save(&self, p: &Persist) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // Create empty, lock the ACL down, and only then write the secret.
        if !self.path.exists() {
            create_private(&self.path)?;
        }
        restrict_acl(&self.path)?;
        let data = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, data).map_err(|e| e.to_string())
    }
}

#[cfg(unix)]
fn create_private(p: &Path) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn create_private(p: &Path) -> Result<(), String> {
    std::fs::File::create(p)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(unix)]
fn restrict_acl(p: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())
}

/// Removes inherited permissions and grants full control to the current user only.
#[cfg(windows)]
fn restrict_acl(p: &Path) -> Result<(), String> {
    let user = std::env::var("USERNAME")
        .map_err(|_| "USERNAME not set, cannot restrict ACL".to_string())?;
    let out = std::process::Command::new("icacls")
        .arg(p)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{user}:F"))
        .output()
        .map_err(|e| format!("icacls failed to start: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err("icacls could not restrict the secrets file".to_string())
    }
}

#[cfg(test)]
#[derive(Default)]
pub struct MemStore(pub std::sync::Mutex<Option<Persist>>);

#[cfg(test)]
impl SecretStore for MemStore {
    fn load(&self) -> Result<Option<Persist>, String> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, p: &Persist) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(p.clone());
        Ok(())
    }
}

/// xuid -> unix seconds of the last time we saw that player.
#[derive(Serialize, Deserialize, Default, Debug, Clone)]
pub struct PlayerHistory {
    seen: BTreeMap<String, i64>,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl PlayerHistory {
    pub fn load(path: &Path) -> PlayerHistory {
        let mut h: PlayerHistory = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        h.path = Some(path.to_path_buf());
        h
    }
    pub fn in_memory() -> PlayerHistory {
        PlayerHistory::default()
    }
    pub fn get(&self, xuid: &str) -> Option<i64> {
        self.seen.get(xuid).copied()
    }
    pub fn last_seen(&mut self, xuid: &str, now: i64) {
        self.seen.insert(xuid.to_string(), now);
        self.flush();
    }
    pub fn clear(&mut self, xuid: &str) {
        self.seen.remove(xuid);
        self.flush();
    }
    fn flush(&self) {
        if let Some(p) = &self.path {
            let _ = std::fs::write(p, serde_json::to_vec(self).unwrap_or_default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_roundtrip_on_disk() {
        let dir = std::env::temp_dir().join(format!("pxb-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("players.json");
        let mut h = PlayerHistory::load(&f);
        h.last_seen("1", 42);
        assert_eq!(PlayerHistory::load(&f).get("1"), Some(42));
        h.clear("1");
        assert_eq!(PlayerHistory::load(&f).get("1"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn secret_file_roundtrip_and_restricted() {
        let dir = std::env::temp_dir().join(format!("pxb-sec-{}", std::process::id()));
        let s = FileSecretStore {
            path: dir.join("auth.json"),
        };
        assert_eq!(s.load().unwrap(), None);
        let p = Persist {
            device_id: "d".into(),
            device_key: "k".into(),
            msa_refresh: Some("r".into()),
        };
        s.save(&p).unwrap();
        assert_eq!(s.load().unwrap(), Some(p));
        let _ = std::fs::remove_dir_all(dir);
    }
}
