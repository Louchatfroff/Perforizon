use horizon_platform::bedrock::{ngrok, secret};
use std::{
    io::BufRead,
    path::{Path, PathBuf},
};

pub fn store_dir(dir: &Path) -> PathBuf {
    dir.join("ngrok")
}

fn open(dir: &Path) -> Result<Box<dyn secret::SecretStore>, String> {
    secret::default_store(&store_dir(dir)).map_err(|e| format!("the secret store: {e}"))
}

pub fn command(dir: &Path, args: &[String]) -> Result<(), String> {
    match args {
        [word] if word == "set" => {
            let stdin = std::io::stdin();
            set(dir, &mut stdin.lock())
        }
        [word] if word == "clear" => clear(dir),
        [word] if word == "status" => {
            println!("{}", status(dir)?);
            Ok(())
        }
        _ => Err("use `ngrok-token set` (the token on stdin), `clear` or `status`".into()),
    }
}

pub fn set(dir: &Path, input: &mut dyn BufRead) -> Result<(), String> {
    let mut line = String::new();
    input
        .read_line(&mut line)
        .map_err(|e| format!("no token read: {e}"))?;
    let token = line.trim();
    if token.is_empty() {
        return Err("no token on stdin".into());
    }
    if !ngrok::valid_token(token) {
        return Err("this does not look like an ngrok authtoken".into());
    }
    ngrok::save_token(open(dir)?.as_ref(), token)
}

pub fn clear(dir: &Path) -> Result<(), String> {
    open(dir)?
        .delete(ngrok::TOKEN_SECRET)
        .map_err(|e| format!("the token was not removed: {e}"))
}

pub fn status(dir: &Path) -> Result<&'static str, String> {
    Ok(if ngrok::load_token(open(dir)?.as_ref()).is_some() {
        "set"
    } else {
        "unset"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = "abcdefghij0123456789ABCDEFGHIJ";

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "horizon-server-ngrok-token-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn set_trims_saves_and_clear_removes() {
        let dir = temp("cycle");
        assert_eq!(status(&dir), Ok("unset"));
        set(&dir, &mut format!("  {FAKE}\r\n").as_bytes()).unwrap();
        assert_eq!(status(&dir), Ok("set"));
        let store = open(&dir).unwrap();
        assert_eq!(ngrok::load_token(store.as_ref()).as_deref(), Some(FAKE));
        clear(&dir).unwrap();
        assert_eq!(status(&dir), Ok("unset"));
        clear(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_bad_token_is_refused_without_echo() {
        let dir = temp("bad");
        let bad = "not a token with spaces!!";
        let error = set(&dir, &mut bad.as_bytes()).unwrap_err();
        assert!(!error.contains(bad), "{error}");
        assert!(set(&dir, &mut "".as_bytes()).is_err());
        assert_eq!(status(&dir), Ok("unset"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
