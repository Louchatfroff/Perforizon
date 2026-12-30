// Copyright (C) rtm516 and other MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! perforizon-xbox-broadcast command line. GPL-3.0-only, derived from MCXboxBroadcast.

use perforizon_xbox_broadcast::app::{self, exit, Deps, Mode};
use perforizon_xbox_broadcast::config::Config;
use perforizon_xbox_broadcast::http::UreqHttp;
use perforizon_xbox_broadcast::raknet::UdpPinger;
use perforizon_xbox_broadcast::rta::WsRta;
use perforizon_xbox_broadcast::signaling::WsConnector;
use perforizon_xbox_broadcast::store::{FileSecretStore, PlayerHistory};
use perforizon_xbox_broadcast::util::{Log, Shutdown, SystemClock};
use serde_json::json;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

const HELP: &str = "perforizon-xbox-broadcast: show a Bedrock server in the Xbox friends list (GPL-3.0, from MCXboxBroadcast)

USAGE: perforizon-xbox-broadcast [OPTIONS]

  (no mode)        publish the session and keep it alive until stopped
  --setup          device-code sign-in only, then exit
  --status         print sign-in and target server state as one JSON line, then exit
  --once           publish one session, then exit

  --config <file>  config file (default: <data-dir>/config.toml, created when missing)
  --data-dir <dir> secrets, player history and default config (default: %LOCALAPPDATA%\\perforizon-xbox-broadcast)
  --no-stdin-watch do not stop when standard input closes
  --version, --help

Output: one JSON object per line on stdout. Events: starting, signin_required, signed_in,
session_published, session_error, friend_added, stopped, signaling_target_ok,
signaling_target_unreachable, signaling_connected, join_offer_received, join_answered, join_failed,
signaling_disconnected (plus log, status, friend_*). The session is only joinable while the join relay
runs: target = Geyser Standalone with NetherNet, see README.md.
Exit codes: 0 ok, 1 internal, 2 config/usage, 3 sign-in needed, 4 account unusable, 5 --once publish failed.
";

fn data_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(p).join("perforizon-xbox-broadcast");
    }
    if let Some(p) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(p).join("perforizon-xbox-broadcast");
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/perforizon-xbox-broadcast")
}

struct Opts {
    mode: Mode,
    config: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    stdin_watch: bool,
}

fn parse_args(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        mode: Mode::Run,
        config: None,
        data_dir: None,
        stdin_watch: true,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--setup" => o.mode = Mode::Setup,
            "--status" => o.mode = Mode::Status,
            "--once" => o.mode = Mode::Once,
            "--probe-session" => o.mode = Mode::Probe,
            "--no-stdin-watch" => o.stdin_watch = false,
            "--config" => o.config = Some(it.next().ok_or("--config needs a path")?.into()),
            "--data-dir" => o.data_dir = Some(it.next().ok_or("--data-dir needs a path")?.into()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(o)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "--version") {
        println!("perforizon-xbox-broadcast {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let shutdown = Shutdown::new();
    let clock = Arc::new(SystemClock(shutdown.clone()));
    let early_log = Log::new(Box::new(std::io::stdout()), false, clock.clone());
    let config_fail = |reason: String| {
        early_log.event("session_error", json!({"reason": reason}));
        early_log.event("stopped", json!({"reason": "config", "code": exit::CONFIG}));
        ExitCode::from(exit::CONFIG as u8)
    };

    let opts = match parse_args(&args) {
        Ok(o) => o,
        Err(e) => {
            eprint!("{e}\n\n{HELP}");
            return config_fail(e);
        }
    };
    let dir = opts.data_dir.clone().unwrap_or_else(data_dir);
    let cfg_path = opts
        .config
        .clone()
        .unwrap_or_else(|| dir.join("config.toml"));
    let cfg = match Config::load_or_create(&cfg_path) {
        Ok(c) => c,
        Err(e) => return config_fail(e),
    };
    let http = match UreqHttp::shared() {
        Ok(h) => h,
        Err(e) => return config_fail(format!("tls init: {e}")),
    };

    let s = shutdown.clone();
    let _ = ctrlc::set_handler(move || s.request());
    if opts.stdin_watch && opts.mode == Mode::Run {
        let s = shutdown.clone();
        std::thread::spawn(move || {
            let mut sink = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut sink);
            s.request(); // parent closed our stdin
        });
    }

    let deps = Deps {
        http,
        clock: clock.clone(),
        store: Arc::new(FileSecretStore {
            path: dir.join("auth.json"),
        }),
        rta: Arc::new(WsRta),
        signaling: Arc::new(WsConnector),
        pinger: Arc::new(UdpPinger),
        log: Log::new(Box::new(std::io::stdout()), cfg.debug, clock),
        shutdown,
        history: PlayerHistory::load(&dir.join("players.json")),
        relay: None,
        tick: Duration::from_secs(1),
    };
    ExitCode::from(app::run(opts.mode, &cfg, deps) as u8)
}
