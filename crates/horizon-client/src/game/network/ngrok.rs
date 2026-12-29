use super::Game;
use horizon_bedrock::{
    ngrok::{self, Phase, Tunnel},
    secret::{self, SecretStore},
};
use horizon_client::{Result, clipboard::Clipboard, options_ui::Link, text::Text};
use serde_json::{Value, json};
use std::path::PathBuf;

pub const HELP: &[&str] = &[
    "ngrok status                   the ngrok tunnel for Java friends: state and public address",
    "ngrok start|stop               open or close the tunnel (the world must be open to LAN, a token must be saved)",
];

pub(super) struct State {
    wanted: bool,
    tunnel: Option<Tunnel>,
    port: u16,
    error: Option<String>,
    announced: Option<String>,
}

pub(super) enum Summary {
    Off,
    Waiting,
    Starting,
    Online(String),
    Failed(String),
}

fn flag_before_dedicated(args: impl IntoIterator<Item = String>) -> bool {
    for arg in args {
        match arg.as_str() {
            "--dedicated" => return false,
            "--ngrok" => return true,
            _ => {}
        }
    }
    false
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
}

fn status_value(wanted: bool, summary: &Summary, token_saved: bool, exe_found: bool) -> Value {
    let (phase, address, error) = match summary {
        Summary::Off => ("off", None, None),
        Summary::Waiting | Summary::Starting => ("starting", None, None),
        Summary::Online(address) => ("online", Some(address.as_str()), None),
        Summary::Failed(why) => ("failed", None, Some(why.as_str())),
    };
    json!({
        "wanted": wanted,
        "phase": phase,
        "address": address,
        "error": error,
        "token_saved": token_saved,
        "exe_found": exe_found,
    })
}

fn dir() -> PathBuf {
    std::env::current_dir().unwrap_or_default()
}

fn store() -> Option<Box<dyn SecretStore>> {
    secret::default_store(&dir().join("ngrok")).ok()
}

impl State {
    pub(super) fn new() -> Self {
        State {
            wanted: flag_before_dedicated(std::env::args().skip(1)),
            tunnel: None,
            port: 0,
            error: None,
            announced: None,
        }
    }

    fn start(&mut self, port: u16) -> Result<()> {
        let exe = ngrok::find_exe(exe_dir().as_deref())
            .ok_or("ngrok.exe was not found: put it beside the game or in the PATH")?;
        let token = store()
            .and_then(|s| ngrok::load_token(&*s))
            .ok_or("no ngrok authtoken saved: copy it, then press Paste token")?;
        self.tunnel = Some(Tunnel::start(&exe, port, &token)?);
        self.port = port;
        self.error = None;
        Ok(())
    }

    fn stop(&mut self) {
        self.tunnel = None;
        self.announced = None;
    }

    pub(super) fn summary(&self) -> Summary {
        if let Some(error) = &self.error {
            return Summary::Failed(error.clone());
        }
        match self.tunnel.as_ref().map(Tunnel::phase) {
            None if self.wanted => Summary::Waiting,
            None => Summary::Off,
            Some(Phase::Starting) => Summary::Starting,
            Some(Phase::Online(address)) => Summary::Online(address),
            Some(Phase::Failed(why)) => Summary::Failed(why),
        }
    }

    pub(super) fn link(&self) -> Link {
        match self.summary() {
            Summary::Off => Link::Off,
            Summary::Waiting => Link::Waiting,
            Summary::Starting => Link::Starting,
            Summary::Online(_) => Link::On,
            Summary::Failed(_) => Link::Problem,
        }
    }
}

impl Game<'_> {
    pub(super) fn ngrok_status_json(&self) -> Value {
        status_value(
            self.ngrok.wanted,
            &self.ngrok.summary(),
            store().and_then(|s| ngrok::load_token(&*s)).is_some(),
            ngrok::find_exe(exe_dir().as_deref()).is_some(),
        )
    }

    pub(super) fn ngrok_shutdown(&mut self) {
        self.ngrok.wanted = false;
        self.ngrok.stop();
    }

    pub(super) fn ngrok_line(&self) -> Text {
        match self.ngrok.summary() {
            Summary::Off => Text::translate("horizon.ngrok.state.off", &[]),
            Summary::Waiting => Text::translate("horizon.ngrok.state.waiting", &[]),
            Summary::Starting => Text::translate("horizon.ngrok.state.starting", &[]),
            Summary::Online(address) => Text::literal(address),
            Summary::Failed(why) => Text::tr("horizon.ngrok.state.failed", &[&why]),
        }
    }

    pub(super) fn tick_ngrok(&mut self) {
        if !self.ngrok.wanted && self.ngrok.tunnel.is_none() {
            return;
        }
        let port = self.lan_port();
        if self.ngrok.tunnel.is_some() && (!self.ngrok.wanted || port != Some(self.ngrok.port)) {
            self.ngrok.stop();
        }
        if self.ngrok.tunnel.is_none()
            && self.ngrok.wanted
            && self.ngrok.error.is_none()
            && let Some(port) = port
            && let Err(e) = self.ngrok.start(port)
        {
            self.ngrok.wanted = false;
            self.ngrok.error = Some(e.to_string());
            self.host_note(Text::tr("horizon.ngrok.start_failed", &[&e]));
        }
        if let Summary::Online(address) = self.ngrok.summary()
            && self.ngrok.announced.as_deref() != Some(&address)
        {
            self.host_note(Text::tr("horizon.ngrok.online", &[&address]));
            self.ngrok.announced = Some(address);
        }
    }

    pub(super) fn ngrok_toggle(&mut self) {
        self.ngrok.error = None;
        self.ngrok.wanted = !self.ngrok.wanted;
        if !self.ngrok.wanted {
            self.ngrok.stop();
        }
    }

    pub(super) fn ngrok_paste_token(&mut self) {
        let text = self.clipboard.get();
        let result = match store() {
            Some(store) => ngrok::save_token(&*store, &text),
            None => Err("the secret store is not available".into()),
        };
        self.ngrok.error = result.err();
        if self.ngrok.error.is_none() {
            self.system_message(Text::translate("horizon.ngrok.token_saved", &[]));
        }
    }

    pub(super) fn ngrok_control(&mut self, words: &[&str]) -> Result<Option<Value>> {
        if words[0] != "ngrok" {
            return Ok(None);
        }
        match words.get(1).copied() {
            Some("status") => Ok(Some(json!({
                "wanted": self.ngrok.wanted,
                "lan_port": self.lan_port(),
                "token_saved": store().and_then(|s| ngrok::load_token(&*s)).is_some(),
                "phase": self.ngrok.tunnel.as_ref().map(Tunnel::phase),
                "error": self.ngrok.error,
            }))),
            Some("start") => {
                self.lan_port()
                    .ok_or("open the world to LAN first (lan open)")?;
                self.ngrok.error = None;
                self.ngrok.wanted = true;
                Ok(Some(json!({ "ok": true })))
            }
            Some("stop") => {
                self.ngrok.wanted = false;
                self.ngrok.stop();
                Ok(Some(json!({ "ok": true })))
            }
            _ => Err("ngrok status|start|stop".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_flag_counts_only_before_dedicated() {
        assert!(flag_before_dedicated(args(&[
            "--ngrok",
            "--dedicated",
            "--nogui"
        ])));
        assert!(!flag_before_dedicated(args(&["--dedicated", "--ngrok"])));
        assert!(!flag_before_dedicated(args(&["--nogui"])));
    }

    #[test]
    fn the_status_maps_each_phase() {
        let online = status_value(
            true,
            &Summary::Online("0.tcp.ngrok.io:1234".into()),
            true,
            true,
        );
        assert_eq!(online["phase"], "online");
        assert_eq!(online["address"], "0.tcp.ngrok.io:1234");
        assert!(online["error"].is_null());
        let failed = status_value(false, &Summary::Failed("bad".into()), false, false);
        assert_eq!(
            (failed["phase"].as_str(), failed["error"].as_str()),
            (Some("failed"), Some("bad"))
        );
        assert_eq!(
            (
                failed["token_saved"].as_bool(),
                failed["exe_found"].as_bool()
            ),
            (Some(false), Some(false))
        );
        assert_eq!(
            status_value(false, &Summary::Off, true, true)["phase"],
            "off"
        );
        assert_eq!(
            status_value(true, &Summary::Waiting, true, true)["phase"],
            "starting"
        );
    }
}
