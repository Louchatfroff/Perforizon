use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug)]
pub enum SecretError {
    BadName(String),
    Io(String),
    Protect(String),
}

impl std::fmt::Display for SecretError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SecretError::BadName(n) => write!(f, "invalid secret name {n:?}"),
            SecretError::Io(m) => write!(f, "secret storage I/O error: {m}"),
            SecretError::Protect(m) => write!(f, "secret protection failed: {m}"),
        }
    }
}

impl std::error::Error for SecretError {}

pub trait SecretStore: Send + Sync {
    fn put(&self, name: &str, secret: &[u8]) -> Result<(), SecretError>;
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, SecretError>;
    fn delete(&self, name: &str) -> Result<(), SecretError>;
}

fn check_name(name: &str) -> Result<(), SecretError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        Ok(())
    } else {
        Err(SecretError::BadName(name.to_string()))
    }
}

#[derive(Default)]
pub struct MemorySecretStore(Mutex<HashMap<String, Vec<u8>>>);

impl SecretStore for MemorySecretStore {
    fn put(&self, name: &str, secret: &[u8]) -> Result<(), SecretError> {
        check_name(name)?;
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), secret.to_vec());
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, SecretError> {
        check_name(name)?;
        Ok(self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned())
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        check_name(name)?;
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name);
        Ok(())
    }
}

pub struct FileSecretStore {
    dir: PathBuf,
}

impl FileSecretStore {
    pub fn new(dir: &Path) -> Result<Self, SecretError> {
        std::fs::create_dir_all(dir).map_err(|e| SecretError::Io(e.to_string()))?;
        Ok(FileSecretStore {
            dir: dir.to_path_buf(),
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.bin"))
    }
}

impl SecretStore for FileSecretStore {
    fn put(&self, name: &str, secret: &[u8]) -> Result<(), SecretError> {
        check_name(name)?;
        let sealed = platform::protect(secret)?;
        let target = self.path(name);
        let tmp = self.dir.join(format!("{name}.tmp"));
        std::fs::write(&tmp, sealed).map_err(|e| SecretError::Io(e.to_string()))?;
        platform::restrict_file(&tmp);
        std::fs::rename(&tmp, &target).map_err(|e| SecretError::Io(e.to_string()))
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, SecretError> {
        check_name(name)?;
        match std::fs::read(self.path(name)) {
            Ok(bytes) => platform::unprotect(&bytes).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(SecretError::Io(e.to_string())),
        }
    }

    fn delete(&self, name: &str) -> Result<(), SecretError> {
        check_name(name)?;
        match std::fs::remove_file(self.path(name)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(SecretError::Io(e.to_string())),
        }
    }
}

pub const PROTECTION: &str = if cfg!(windows) {
    "dpapi-current-user"
} else {
    "plain-file-mode-0600"
};

#[cfg(windows)]
mod platform {
    use super::SecretError;
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb: u32,
        pb: *mut u8,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            data_in: *const DataBlob,
            description: *const u16,
            entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            data_in: *const DataBlob,
            description: *mut *mut u16,
            entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    const UI_FORBIDDEN: u32 = 0x1;
    const ENTROPY: &[u8] = b"horizon-bedrock-v1";

    fn blob(data: &[u8]) -> DataBlob {
        DataBlob {
            cb: data.len() as u32,
            pb: data.as_ptr() as *mut u8,
        }
    }

    fn take(out: DataBlob) -> Vec<u8> {
        let v = unsafe { std::slice::from_raw_parts(out.pb, out.cb as usize).to_vec() };
        unsafe { LocalFree(out.pb.cast()) };
        v
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, SecretError> {
        let input = blob(data);
        let entropy = blob(ENTROPY);
        let mut out = DataBlob {
            cb: 0,
            pb: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(SecretError::Protect("CryptProtectData failed".into()));
        }
        Ok(take(out))
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, SecretError> {
        let input = blob(data);
        let entropy = blob(ENTROPY);
        let mut out = DataBlob {
            cb: 0,
            pb: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(SecretError::Protect(
                "CryptUnprotectData failed (a different Windows user or machine?)".into(),
            ));
        }
        Ok(take(out))
    }

    pub fn restrict_file(path: &std::path::Path) {
        use std::os::windows::process::CommandExt;
        let Ok(user) = std::env::var("USERNAME") else {
            return;
        };
        let _ = std::process::Command::new("icacls")
            .arg(path)
            .args(["/inheritance:r", "/grant:r"])
            .arg(format!("{user}:F"))
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

#[cfg(not(windows))]
mod platform {
    use super::SecretError;

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, SecretError> {
        Ok(data.to_vec())
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, SecretError> {
        Ok(data.to_vec())
    }

    #[cfg(unix)]
    pub fn restrict_file(path: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }

    #[cfg(not(unix))]
    pub fn restrict_file(_path: &std::path::Path) {}
}

pub fn restrict_to_current_user(path: &Path) {
    platform::restrict_file(path);
}

pub const XBOX_CACHE_SECRET: &str = "xbox-cache";
pub const XBOX_CACHE_FILE: &str = "auth.json";

pub fn unseal_xbox_cache(store: &dyn SecretStore, xbox_dir: &Path) -> Result<bool, SecretError> {
    let target = xbox_dir.join(XBOX_CACHE_FILE);
    if target.exists() {
        return Ok(false);
    }
    let Some(bytes) = store.get(XBOX_CACHE_SECRET)? else {
        return Ok(false);
    };
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| SecretError::Io(e.to_string()))?;
    }
    std::fs::write(&target, bytes).map_err(|e| SecretError::Io(e.to_string()))?;
    platform::restrict_file(&target);
    Ok(true)
}

pub fn seal_xbox_cache(store: &dyn SecretStore, xbox_dir: &Path) -> Result<bool, SecretError> {
    let source = xbox_dir.join(XBOX_CACHE_FILE);
    let bytes = match std::fs::read(&source) {
        Ok(b) if !b.is_empty() => b,
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(SecretError::Io(e.to_string())),
    };
    store.put(XBOX_CACHE_SECRET, &bytes)?;
    std::fs::remove_file(&source).map_err(|e| SecretError::Io(e.to_string()))?;
    Ok(true)
}

pub fn default_store(secrets_dir: &Path) -> Result<Box<dyn SecretStore>, SecretError> {
    Ok(Box::new(FileSecretStore::new(secrets_dir)?))
}

#[cfg(test)]
pub fn scratch_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "horizon-bedrock-test-{}-{tag}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_roundtrip_and_name_rules() {
        let s = MemorySecretStore::default();
        assert_eq!(s.get("a").unwrap(), None);
        s.put("a", b"x").unwrap();
        assert_eq!(s.get("a").unwrap().unwrap(), b"x");
        s.delete("a").unwrap();
        assert_eq!(s.get("a").unwrap(), None);
        for bad in ["", "../x", "a b", "a/b"] {
            assert!(s.put(bad, b"x").is_err(), "{bad}");
        }
    }

    #[test]
    fn file_store_roundtrip_and_the_file_is_not_plaintext_on_windows() {
        let dir = scratch_dir("secret");
        let s = FileSecretStore::new(&dir).unwrap();
        let secret = b"refresh-token-0123456789-refresh-token";
        s.put("tok", secret).unwrap();
        assert_eq!(s.get("tok").unwrap().unwrap(), secret);
        let raw = std::fs::read(dir.join("tok.bin")).unwrap();
        if cfg!(windows) {
            assert!(!raw.windows(secret.len()).any(|w| w == secret));
        }
        s.put("tok", b"second").unwrap();
        assert_eq!(s.get("tok").unwrap().unwrap(), b"second");
        s.delete("tok").unwrap();
        s.delete("tok").unwrap();
        assert_eq!(s.get("tok").unwrap(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn xbox_cache_is_moved_into_the_store_and_back() {
        let dir = scratch_dir("seal");
        let store = MemorySecretStore::default();
        assert!(!seal_xbox_cache(&store, &dir).unwrap());
        assert!(!unseal_xbox_cache(&store, &dir).unwrap());
        let cache = dir.join(XBOX_CACHE_FILE);
        std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
        std::fs::write(&cache, b"{\"token\":1}").unwrap();
        assert!(seal_xbox_cache(&store, &dir).unwrap());
        assert!(!cache.exists());
        assert!(unseal_xbox_cache(&store, &dir).unwrap());
        assert_eq!(std::fs::read(&cache).unwrap(), b"{\"token\":1}");
        assert!(!unseal_xbox_cache(&store, &dir).unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}
