use crate::secret::{SecretError, SecretStore};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

pub const TOKEN_SECRET: &str = "ngrok-authtoken";

const MAX_ERROR: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Default, serde::Serialize)]
pub enum Phase {
    #[default]
    Starting,
    Online(String),
    Failed(String),
}

pub fn parse_line(line: &str) -> Option<Phase> {
    let v: Value = serde_json::from_str(line).ok()?;
    let text = |key: &str| v.get(key).and_then(Value::as_str);
    if text("msg") == Some("started tunnel") {
        let url = text("url")?;
        let address = url.strip_prefix("tcp://")?;
        return (!address.is_empty()).then(|| Phase::Online(address.to_string()));
    }
    let level = text("lvl")?;
    if matches!(level, "eror" | "error" | "crit") {
        let why = text("err").or_else(|| text("msg"))?;
        let first = why.lines().find(|l| !l.trim().is_empty())?;
        return Some(Phase::Failed(
            first.trim().chars().take(MAX_ERROR).collect(),
        ));
    }
    None
}

pub fn valid_token(token: &str) -> bool {
    (20..=120).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn save_token(store: &dyn SecretStore, token: &str) -> Result<(), String> {
    let token = token.trim();
    if !valid_token(token) {
        return Err("this does not look like an ngrok authtoken".into());
    }
    store
        .put(TOKEN_SECRET, token.as_bytes())
        .map_err(|e: SecretError| e.to_string())
}

pub fn load_token(store: &dyn SecretStore) -> Option<String> {
    let bytes = store.get(TOKEN_SECRET).ok()??;
    let token = String::from_utf8(bytes).ok()?;
    valid_token(&token).then_some(token)
}

pub fn find_exe(exe_dir: Option<&Path>) -> Option<PathBuf> {
    let name = if cfg!(windows) { "ngrok.exe" } else { "ngrok" };
    let path = std::env::var_os("PATH").unwrap_or_default();
    exe_dir
        .map(Path::to_path_buf)
        .into_iter()
        .chain(std::env::split_paths(&path))
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

pub struct Tunnel {
    child: Mutex<Child>,
    phase: Arc<Mutex<Phase>>,
}

#[cfg(windows)]
fn hide_and_lower(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000 | 0x0000_4000);
}

#[cfg(not(windows))]
fn hide_and_lower(_cmd: &mut Command) {}

impl Tunnel {
    pub fn start(exe: &Path, port: u16, token: &str) -> Result<Tunnel, String> {
        let mut cmd = Command::new(exe);
        cmd.args([
            "tcp",
            &port.to_string(),
            "--log",
            "stdout",
            "--log-format",
            "json",
        ])
        .env("NGROK_AUTHTOKEN", token);
        Self::run(cmd)
    }

    fn run(mut cmd: Command) -> Result<Tunnel, String> {
        hide_and_lower(&mut cmd);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("ngrok did not start: {e}"))?;
        crate::job::adopt(&child);
        let stdout = child.stdout.take().ok_or("ngrok has no output")?;
        let phase = Arc::new(Mutex::new(Phase::Starting));
        let shared = phase.clone();
        std::thread::Builder::new()
            .name("ngrok output".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Some(next) = parse_line(&line) {
                        *shared.lock().unwrap_or_else(|e| e.into_inner()) = next;
                    }
                }
                let mut now = shared.lock().unwrap_or_else(|e| e.into_inner());
                if !matches!(*now, Phase::Failed(_)) {
                    *now = Phase::Failed("ngrok stopped".into());
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Tunnel {
            child: Mutex::new(child),
            phase,
        })
    }

    pub fn phase(&self) -> Phase {
        self.phase.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn stop(&self) {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::MemorySecretStore;

    #[test]
    fn the_started_tunnel_line_gives_the_public_address() {
        let line = r#"{"lvl":"info","msg":"started tunnel","obj":"tunnels","name":"command_line","addr":"//localhost:25565","url":"tcp://0.tcp.eu.ngrok.io:12345"}"#;
        assert_eq!(
            parse_line(line),
            Some(Phase::Online("0.tcp.eu.ngrok.io:12345".into()))
        );
    }

    #[test]
    fn error_lines_give_the_first_line_of_the_reason() {
        let line = r#"{"lvl":"eror","msg":"command failed","err":"authentication failed: bad token\nERR_NGROK_105\n"}"#;
        assert_eq!(
            parse_line(line),
            Some(Phase::Failed("authentication failed: bad token".into()))
        );
        let long = format!(r#"{{"lvl":"crit","err":"{}"}}"#, "x".repeat(500));
        let Some(Phase::Failed(why)) = parse_line(&long) else {
            panic!("expected a failure");
        };
        assert_eq!(why.len(), MAX_ERROR);
    }

    #[test]
    fn other_lines_are_ignored() {
        assert_eq!(
            parse_line(r#"{"lvl":"info","msg":"open config file"}"#),
            None
        );
        assert_eq!(
            parse_line(r#"{"lvl":"info","msg":"started tunnel","url":"https://a.ngrok.io"}"#),
            None
        );
        assert_eq!(parse_line("not json"), None);
    }

    #[test]
    fn tokens_are_checked_and_kept_in_the_store() {
        let store = MemorySecretStore::default();
        let token = "2abcDEF_ghiJKL0123456789xyz";
        assert!(save_token(&store, " 12 ").is_err());
        assert!(save_token(&store, "has spaces in it, not a token").is_err());
        assert_eq!(load_token(&store), None);
        save_token(&store, &format!(" {token}\n")).unwrap();
        assert_eq!(load_token(&store).as_deref(), Some(token));
    }

    #[test]
    fn the_executable_is_found_beside_the_game_first() {
        let dir = std::env::temp_dir().join(format!("hz-ngrok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = if cfg!(windows) { "ngrok.exe" } else { "ngrok" };
        assert_ne!(
            find_exe(Some(&dir)).as_deref(),
            Some(dir.join(name).as_path())
        );
        std::fs::write(dir.join(name), b"x").unwrap();
        assert_eq!(find_exe(Some(&dir)), Some(dir.join(name)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_running_process_reports_its_tunnel() {
        let line = r#"{"lvl":"info","msg":"started tunnel","url":"tcp://1.tcp.ngrok.io:4321"}"#;
        let file = std::env::temp_dir().join(format!("hz-ngrok-out-{}.txt", std::process::id()));
        std::fs::write(&file, format!("{line}\r\n")).unwrap();
        let path = file.display().to_string();
        let cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", &format!("type {path} & ping -n 6 127.0.0.1 >nul")]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", &format!("cat {path}; echo; sleep 5")]);
            c
        };
        let tunnel = Tunnel::run(cmd).unwrap();
        let mut phase = tunnel.phase();
        for _ in 0..100 {
            if !matches!(phase, Phase::Starting) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            phase = tunnel.phase();
        }
        let _ = std::fs::remove_file(file);
        assert_eq!(phase, Phase::Online("1.tcp.ngrok.io:4321".into()));
    }
}
