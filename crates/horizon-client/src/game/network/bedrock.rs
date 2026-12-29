use super::Game;
use horizon_bedrock::{
    Bridge, Config, HostCallbacks, LogEntry, Player, SessionState, events::LogLevel,
};
use horizon_client::{Result, lan::bedrock_login, options_ui::Link, text::Text};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub(super) const FILE: &str = "horizon-bedrock.json";
const MAX_EVENTS: usize = 256;
const POLL_TICKS: u32 = 10;
const MAX_PING_LINES: usize = 4;

pub const HELP: &[&str] = &[
    "bedrock status                 the Bedrock friends bridge: state, companions, sign-in prompt",
    "bedrock start|stop             start or stop the bridge for this session (the world must be open to LAN)",
    "bedrock log [N]                the newest N connection log lines (default 50)",
    "bedrock diag                   what is wrong and how to fix it",
    "bedrock players                the Bedrock players connected now",
    "bedrock setup                  sign the Xbox broadcaster in (the code and URL show in status)",
];

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Saved {
    #[serde(rename = "bedrockFriends")]
    bedrock_friends: bool,
    #[serde(flatten)]
    config: Config,
}

enum Event {
    Joined(String),
    Left(String),
}

struct Callbacks(Arc<Mutex<Vec<Event>>>);

impl Callbacks {
    fn push(&self, event: Event) {
        let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if queue.len() < MAX_EVENTS {
            queue.push(event);
        }
    }
}

impl HostCallbacks for Callbacks {
    fn player_joined(&self, player: &Player) {
        self.push(Event::Joined(player.bedrock_name.clone()));
    }
    fn player_left(&self, player: &Player) {
        self.push(Event::Left(player.bedrock_name.clone()));
    }
    fn log_entry(&self, entry: &LogEntry) {
        match entry.level {
            LogLevel::Error => log::error!("[Bedrock {:?}] {}", entry.source, entry.message),
            LogLevel::Warn => log::warn!("[Bedrock {:?}] {}", entry.source, entry.message),
            _ => log::info!("[Bedrock {:?}] {}", entry.source, entry.message),
        }
    }
}

pub(super) enum Summary {
    Off,
    Waiting,
    Starting,
    Running(u32),
    Degraded(String),
    Failed(String),
}

pub(super) struct State {
    wanted: bool,
    java_port: Option<u16>,
    saved: Saved,
    bridge: Option<Arc<Bridge>>,
    running: bool,
    stopping: Option<std::thread::JoinHandle<()>>,
    port: u16,
    events: Arc<Mutex<Vec<Event>>>,
    error: Option<String>,
    setup: Arc<Mutex<Option<String>>>,
    announced_sign_in: Option<String>,
    ticks: u32,
    pub(super) diag_scroll: Cell<f32>,
}

fn dir() -> PathBuf {
    std::env::current_dir().unwrap_or_default()
}

fn command_line() -> (bool, Option<u16>) {
    let mut wanted = false;
    let mut port = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dedicated" => break,
            "--bedrock-friends" => wanted = true,
            "--bedrock-java-port" => port = args.next().and_then(|p| p.parse().ok()),
            _ => {}
        }
    }
    (wanted, port)
}

impl State {
    pub(super) fn new() -> Self {
        let (flag, java_port) = command_line();
        let saved = std::fs::read_to_string(dir().join(FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<Saved>(&text).ok())
            .unwrap_or_default();
        State {
            wanted: flag || saved.bedrock_friends,
            java_port,
            saved,
            bridge: None,
            running: false,
            stopping: None,
            port: 0,
            events: Arc::default(),
            error: None,
            setup: Arc::default(),
            announced_sign_in: None,
            ticks: 0,
            diag_scroll: Cell::new(0.0),
        }
    }

    fn idle(&self) -> bool {
        !self.wanted && !self.running
    }

    fn build(&self, lan_port: u16) -> Arc<Bridge> {
        let mut config = self.saved.config.clone();
        config.enabled = true;
        config.java_port = self.java_port.unwrap_or(lan_port);
        if config.data_dir.is_relative() {
            config.data_dir = dir().join(&config.data_dir);
        }
        Arc::new(Bridge::new(
            config,
            Arc::new(Callbacks(self.events.clone())),
        ))
    }

    fn start(&mut self, lan_port: u16) -> Result<()> {
        if !self.stopped() {
            return Err("the bridge is still stopping, try again in a moment".into());
        }
        let bridge = self.build(lan_port);
        bridge.start().map_err(|e| e.to_string())?;
        if !bedrock_login::install(&bridge) {
            log::warn!(
                "Bedrock friends: the Floodgate key could not be read, logins are not accepted"
            );
        }
        self.bridge = Some(bridge);
        self.running = true;
        self.port = lan_port;
        self.error = None;
        Ok(())
    }

    fn stop(&mut self) {
        self.release(false);
    }

    fn release(&mut self, wait: bool) {
        if self.running {
            bedrock_login::clear();
            if let Some(bridge) = self.bridge.take() {
                let worker = bridge.clone();
                match std::thread::Builder::new()
                    .name("Bedrock stop".into())
                    .spawn(move || worker.stop())
                {
                    Ok(handle) => self.stopping = Some(handle),
                    Err(_) => bridge.stop(),
                }
            }
        }
        self.running = false;
        if wait && let Some(handle) = self.stopping.take() {
            let _ = handle.join();
        }
    }

    fn stopped(&mut self) -> bool {
        if self.stopping.as_ref().is_some_and(|h| h.is_finished()) {
            self.stopping = None;
        }
        self.stopping.is_none()
    }

    fn save(&self) {
        let saved = Saved {
            bedrock_friends: self.wanted,
            config: self.saved.config.clone(),
        };
        if let Ok(text) = serde_json::to_string_pretty(&saved) {
            let _ = std::fs::write(dir().join(FILE), text);
        }
    }

    pub(super) fn summary(&self) -> Summary {
        if let Some(error) = &self.error {
            return Summary::Failed(error.clone());
        }
        let Some(bridge) = self.bridge.as_ref().filter(|_| self.running) else {
            return if self.wanted {
                Summary::Waiting
            } else {
                Summary::Off
            };
        };
        match bridge.status().state {
            SessionState::Off | SessionState::Stopped => Summary::Off,
            SessionState::Starting => Summary::Starting,
            SessionState::Running { players } => Summary::Running(players),
            SessionState::Degraded { reason } => Summary::Degraded(
                bridge
                    .diagnose()
                    .into_iter()
                    .next()
                    .map_or(reason, |d| diag_text(&d, "title")),
            ),
        }
    }

    pub(super) fn link(&self) -> Link {
        match self.summary() {
            Summary::Off => Link::Off,
            Summary::Waiting => Link::Waiting,
            Summary::Starting => Link::Starting,
            Summary::Running(_) => Link::On,
            Summary::Degraded(_) | Summary::Failed(_) => Link::Problem,
        }
    }

    pub(super) fn bridge(&self) -> Option<&Arc<Bridge>> {
        self.bridge.as_ref().filter(|_| self.running)
    }

    pub(super) fn scroll(&self, delta: f32) {
        self.diag_scroll
            .set((self.diag_scroll.get() - delta.signum() * 30.0).max(0.0));
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.release(true);
    }
}

pub(super) fn diag_text(d: &horizon_bedrock::Diagnosis, part: &str) -> String {
    let default = match part {
        "title" => &d.title,
        "explanation" => &d.explanation,
        _ => &d.suggested_fix,
    };
    horizon_client::lang::get_or(&format!("{}.{part}", d.code.key()), default)
}

fn status_value(
    wanted: bool,
    running: bool,
    error: Option<&str>,
    summary: &Summary,
    sign_in: Option<(&str, &str)>,
) -> Value {
    let (state, players, reason) = match summary {
        Summary::Off => ("off", 0, None),
        Summary::Waiting => ("waiting", 0, None),
        Summary::Starting => ("starting", 0, None),
        Summary::Running(n) => ("running", *n, None),
        Summary::Degraded(why) => ("degraded", 0, Some(why.as_str())),
        Summary::Failed(why) => ("failed", 0, Some(why.as_str())),
    };
    json!({
        "wanted": wanted,
        "running": running,
        "error": error.or(reason),
        "players": players,
        "state": state,
        "sign_in": sign_in.map(|(url, code)| json!({ "url": url, "code": code })),
    })
}

impl Game<'_> {
    pub(super) fn bedrock_status_json(&self) -> Value {
        let prompt = self.bedrock.bridge().and_then(|b| b.status().xbox_sign_in);
        status_value(
            self.bedrock.wanted,
            self.bedrock.running,
            self.bedrock.error.as_deref(),
            &self.bedrock.summary(),
            prompt.as_ref().map(|p| (p.url.as_str(), p.code.as_str())),
        )
    }

    pub(super) fn host_note(&mut self, text: Text) {
        if self.options.dedicated.is_some() {
            log::info!("{}", text.plain());
        } else {
            self.system_message(text);
        }
    }

    pub(super) fn tick_bedrock(&mut self) {
        if self.bedrock.idle() {
            return;
        }
        let port = self.lan_port();
        if self.bedrock.running && (!self.bedrock.wanted || port != Some(self.bedrock.port)) {
            self.bedrock.stop();
        }
        if !self.bedrock.running
            && self.bedrock.wanted
            && self.bedrock.stopped()
            && let Some(port) = port
            && let Err(e) = self.bedrock.start(port)
        {
            self.bedrock.wanted = false;
            self.bedrock.error = Some(e.to_string());
            self.host_note(Text::tr("horizon.bedrock.start_failed", &[&e]));
        }
        self.bedrock.ticks = self.bedrock.ticks.wrapping_add(1);
        if !self.bedrock.running || !self.bedrock.ticks.is_multiple_of(POLL_TICKS) {
            return;
        }
        let events = std::mem::take(
            &mut *self
                .bedrock
                .events
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        for event in events {
            let message = match event {
                Event::Joined(name) => Text::tr("horizon.bedrock.player_joined", &[&name]),
                Event::Left(name) => Text::tr("horizon.bedrock.player_left", &[&name]),
            };
            self.host_note(message);
        }
        self.bedrock_announce_sign_in();
    }

    fn bedrock_announce_sign_in(&mut self) {
        let prompt = self.bedrock.bridge().and_then(|b| b.status().xbox_sign_in);
        match prompt {
            Some(p) if self.bedrock.announced_sign_in.as_deref() != Some(&p.code) => {
                self.host_note(Text::tr("horizon.bedrock.sign_in", &[&p.url, &p.code]));
                self.bedrock.announced_sign_in = Some(p.code);
            }
            None => self.bedrock.announced_sign_in = None,
            _ => {}
        }
    }

    pub(super) fn bedrock_shutdown(&mut self) {
        self.bedrock.release(true);
    }

    pub(super) fn bedrock_toggle(&mut self) {
        self.bedrock.error = None;
        self.bedrock.wanted = !self.bedrock.wanted;
        self.bedrock.save();
        if !self.bedrock.wanted {
            self.bedrock.stop();
        }
    }

    pub(in crate::game) fn bedrock_ping_lines(&self) -> Vec<(String, u32)> {
        let Some(bridge) = self.bedrock.bridge() else {
            return Vec::new();
        };
        bridge
            .players()
            .into_iter()
            .filter_map(|p| Some((p.bedrock_name, p.ping_ms?)))
            .take(MAX_PING_LINES)
            .map(|(name, ms)| {
                let color = match ms {
                    m if m <= 60 => 0xFF55FF55,
                    m if m <= 150 => 0xFFFFFF55,
                    _ => 0xFFFF5555,
                };
                (format!("{name} {ms} ms"), color)
            })
            .collect()
    }

    pub(super) fn bedrock_control(&mut self, words: &[&str]) -> Result<Option<Value>> {
        if words[0] != "bedrock" {
            return Ok(None);
        }
        let bridge = self.bedrock.bridge().cloned();
        let need = || {
            bridge
                .clone()
                .ok_or("the bridge is not running: bedrock start")
        };
        match words.get(1).copied() {
            Some("status") => Ok(Some(json!({
                "wanted": self.bedrock.wanted,
                "running": self.bedrock.running,
                "lan_port": self.lan_port(),
                "error": self.bedrock.error,
                "setup": *self.bedrock.setup.lock().unwrap_or_else(|e| e.into_inner()),
                "status": self.bedrock.bridge.as_ref().map(|b| b.status()),
            }))),
            Some("start") => {
                let port = self
                    .lan_port()
                    .ok_or("open the world to LAN first (lan open)")?;
                if !self.bedrock.running {
                    self.bedrock.wanted = true;
                    self.bedrock.error = None;
                    if let Err(e) = self.bedrock.start(port) {
                        self.bedrock.wanted = false;
                        return Err(e);
                    }
                }
                Ok(Some(json!({ "ok": true, "lan_port": port })))
            }
            Some("stop") => {
                self.bedrock.wanted = false;
                self.bedrock.stop();
                Ok(Some(json!({ "ok": true })))
            }
            Some("log") => {
                let count = words.get(2).map_or(Ok(50), |n| n.parse::<usize>())?;
                Ok(Some(json!({ "log": need()?.log(count) })))
            }
            Some("diag") => Ok(Some(json!({ "diagnoses": need()?.diagnose() }))),
            Some("players") => Ok(Some(json!({ "players": need()?.players() }))),
            Some("setup") => {
                if self.bedrock.running {
                    return Err("stop the bridge first: bedrock stop".into());
                }
                let lan_port = self.lan_port().unwrap_or(25565);
                let bridge = self
                    .bedrock
                    .bridge
                    .clone()
                    .unwrap_or_else(|| self.bedrock.build(lan_port));
                self.bedrock.bridge = Some(bridge.clone());
                let result = self.bedrock.setup.clone();
                *result.lock().unwrap_or_else(|e| e.into_inner()) = Some("pending".into());
                std::thread::Builder::new()
                    .name("Bedrock sign-in".into())
                    .spawn(move || {
                        let text = match bridge.xbox_sign_in() {
                            Ok(()) => "signed in".to_owned(),
                            Err(e) => e.to_string(),
                        };
                        log::info!("Bedrock friends sign-in: {text}");
                        *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(text);
                    })?;
                Ok(Some(
                    json!({ "ok": true, "note": "the code and URL appear in bedrock status" }),
                ))
            }
            _ => Err("bedrock status|start|stop|log [N]|diag|players|setup".into()),
        }
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    #[test]
    fn the_status_names_state_players_and_sign_in() {
        let off = status_value(false, false, None, &Summary::Off, None);
        assert_eq!(off["state"], "off");
        assert_eq!(off["players"], 0);
        assert!(off["error"].is_null() && off["sign_in"].is_null());
        let up = status_value(true, true, None, &Summary::Running(3), None);
        assert_eq!(
            (up["state"].as_str(), up["players"].as_u64()),
            (Some("running"), Some(3))
        );
        let prompt = status_value(
            true,
            true,
            None,
            &Summary::Starting,
            Some(("https://x.test/l", "AB12")),
        );
        assert_eq!(prompt["sign_in"]["code"], "AB12");
        assert_eq!(prompt["sign_in"]["url"], "https://x.test/l");
        let failed = status_value(
            false,
            false,
            Some("no java"),
            &Summary::Failed("no java".into()),
            None,
        );
        assert_eq!(
            (failed["state"].as_str(), failed["error"].as_str()),
            (Some("failed"), Some("no java"))
        );
        let slow = status_value(true, true, None, &Summary::Degraded("slow".into()), None);
        assert_eq!(
            (slow["state"].as_str(), slow["error"].as_str()),
            (Some("degraded"), Some("slow"))
        );
    }
}
