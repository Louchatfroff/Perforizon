use super::*;
use crate::diagnose::DiagCode;
use crate::fakes::{FakeDownloader, FakeEnv, FakeRun, FakeSpawner};
use crate::secret::{MemorySecretStore, scratch_dir};
use crate::session::ManualClock;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const GEYSER_SHA: &str = "e17515bc4d3bba3bed51bf1ca3cb79038c7fce9fdbefed353617015ca5634c89";
const PROMPT: &str = r#"{"ts":1,"event":"signin_required","code":"AB12CD34","url":"https://www.microsoft.com/link","expires_in":900}"#;
const XBOX: &str = "config.toml";
const READY: &str = "[10:00:05 INFO] Done (4.2s)! Run /geyser help for help!";
const JOIN: &str =
    "[10:01:00 INFO] Steve Jobs (logged in as: .Steve_Jobs) has connected to the Java server";
const LEAVE: &str =
    "[10:02:00 INFO] Steve Jobs has disconnected from the Java server because of Disconnected";

#[derive(Default)]
struct Recorder(Mutex<Vec<String>>);

impl Recorder {
    fn events(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl HostCallbacks for Recorder {
    fn state_changed(&self, state: &SessionState) {
        self.0.lock().unwrap().push(format!("state:{state:?}"));
    }

    fn player_joined(&self, p: &Player) {
        self.0.lock().unwrap().push(format!("join:{}", p.java_name));
    }

    fn player_left(&self, p: &Player) {
        self.0.lock().unwrap().push(format!("left:{}", p.java_name));
    }
}

struct Rig {
    bridge: Bridge,
    spawner: Arc<FakeSpawner>,
    clock: Arc<ManualClock>,
    host: Arc<Recorder>,
}

fn config(tag: &str) -> Config {
    Config {
        enabled: true,
        data_dir: scratch_dir(tag),
        backoff_initial_ms: 2,
        backoff_max_ms: 8,
        stop_timeout_ms: 150,
        ..Config::default()
    }
}

fn rig(cfg: Config, with_java: bool) -> Rig {
    rig_with(cfg, with_java, true)
}

fn rig_with(cfg: Config, with_java: bool, with_broadcaster: bool) -> Rig {
    let spawner = Arc::new(FakeSpawner::default());
    let env = FakeEnv::default();
    if with_java {
        env.with_java_on_path();
    }
    if with_broadcaster {
        env.with_broadcaster_next_to_game();
    }
    crate::fakes::set_geyser_addresses();
    let dl = FakeDownloader::default();
    dl.with_text(
        &companion::geyser_build_url(crate::fakes::GEYSER_VERSIONS),
        &format!(
            r#"{{"version":"2.12.1","build":1317,"downloads":{{"standalone":{{"sha256":"{GEYSER_SHA}"}}}}}}"#
        ),
    );
    dl.with_file(
        &companion::geyser_download_url(crate::fakes::GEYSER_VERSIONS, "2.12.1", 1317),
        b"geyser-jar-bytes",
    );
    let clock = Arc::new(ManualClock::new(1_000_000));
    let host = Arc::new(Recorder::default());
    let services = BridgeServices {
        spawner: spawner.clone(),
        downloader: Arc::new(dl),
        env: Arc::new(env),
        clock: clock.clone(),
        secrets: Some(Arc::new(MemorySecretStore::default())),
        poll_ms: 2,
    };
    Rig {
        bridge: Bridge::with_services(cfg, host.clone(), services),
        spawner,
        clock,
        host,
    }
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_state(b: &Bridge, want: SessionState) {
    let end = Instant::now() + Duration::from_secs(5);
    while b.status().state != want {
        assert!(
            Instant::now() < end,
            "timed out waiting for {want:?}, now {:?}",
            b.status().state
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn degraded(reason: &str) -> SessionState {
    SessionState::Degraded {
        reason: reason.into(),
    }
}

#[test]
fn full_life_cycle_with_sign_in_players_ping_and_stop() {
    let r = rig(config("life"), true);
    assert_eq!(r.bridge.status().state, SessionState::Off);
    assert!(r.bridge.diagnose().is_empty());
    r.spawner.script(
        "geyser-standalone",
        vec![FakeRun::hold(&[
            "[10:00:01 INFO] Started Geyser on UDP port 19132",
            READY,
        ])],
    );
    r.spawner.script(XBOX, vec![FakeRun::hold(&[PROMPT])]);
    r.bridge.start().unwrap();
    wait_state(&r.bridge, degraded("Xbox sign-in required"));
    let st = r.bridge.status();
    assert_eq!(st.geyser, CompanionState::Running);
    let prompt = st.xbox_sign_in.unwrap();
    assert_eq!(prompt.code, "AB12CD34");
    assert_eq!(prompt.url, "https://www.microsoft.com/link");
    assert_eq!(st.geyser_version.as_deref(), Some("2.12.1-1317"));
    let d = r.bridge.diagnose();
    assert!(
        d.iter()
            .any(|d| d.code == DiagCode::XboxSignInRequired && d.explanation.contains("AB12CD34"))
    );

    assert!(r.spawner.send(
        XBOX,
        r#"{"event":"signed_in","gamertag":"HostTag","xuid":"2535428693106128"}"#
    ));
    assert!(
        r.spawner
            .send(XBOX, r#"{"event":"session_published","version":"26.50"}"#)
    );
    wait_state(&r.bridge, SessionState::Running { players: 0 });
    let st = r.bridge.status();
    assert!(st.xbox_session_active && st.xbox_sign_in.is_none());
    assert_eq!(st.xbox_gamertag.as_deref(), Some("HostTag"));
    assert_eq!(st.xbox, CompanionState::Running);

    assert!(r.spawner.send("geyser-standalone", JOIN));
    wait_state(&r.bridge, SessionState::Running { players: 1 });
    let players = r.bridge.players();
    assert_eq!(players[0].bedrock_name, "Steve Jobs");
    assert_eq!(players[0].java_name, ".Steve_Jobs");
    assert!(r.bridge.set_player_ping(".Steve_Jobs", 42));
    assert!(!r.bridge.set_player_ping("nobody", 1));
    assert_eq!(r.bridge.ping_of(".Steve_Jobs"), Some(42));

    assert!(r.spawner.send("geyser-standalone", LEAVE));
    wait_state(&r.bridge, SessionState::Running { players: 0 });
    assert_eq!(r.bridge.ping_of(".Steve_Jobs"), None);

    let log = r.bridge.log(100);
    assert!(
        log.iter()
            .any(|e| e.source == Source::Geyser && e.message.contains("has connected"))
    );
    assert!(log.iter().all(|e| e.ts_ms == 1_000_000));
    r.clock.advance(5);
    r.bridge.report_relay_unreachable(true);
    assert!(
        r.bridge
            .diagnose()
            .iter()
            .any(|d| d.code == DiagCode::RelayUnreachable)
    );
    assert_eq!(r.bridge.log_since(1_000_000).len(), 1);

    r.bridge.stop();
    let st = r.bridge.status();
    assert_eq!(st.state, SessionState::Stopped);
    assert_eq!(st.geyser, CompanionState::Stopped);
    assert_eq!(r.spawner.stop_requests.load(Ordering::SeqCst), 2);
    assert_eq!(r.spawner.kills.load(Ordering::SeqCst), 0);
    let events = r.host.events();
    assert!(events.contains(&"join:.Steve_Jobs".to_string()));
    assert!(events.contains(&"left:.Steve_Jobs".to_string()));
    assert_eq!(events.last().unwrap(), "state:Stopped");
    let specs = r.spawner.spawned();
    assert!(specs.iter().all(|s| s.low_priority));
    assert_eq!(specs.len(), 2);
}

#[test]
fn a_missing_java_runtime_is_reported_and_nothing_is_spawned() {
    let r = rig(config("nojava"), false);
    r.bridge.start().unwrap();
    wait_state(&r.bridge, degraded("No Java runtime found"));
    assert!(
        r.bridge
            .diagnose()
            .iter()
            .any(|d| d.code == DiagCode::NoJavaRuntime)
    );
    assert!(r.spawner.spawned().is_empty());
    r.bridge.stop();
    assert_eq!(r.bridge.status().state, SessionState::Stopped);
}

#[test]
fn an_old_java_runtime_is_reported() {
    let r = rig(config("oldjava"), true);
    r.spawner
        .set_java_output(Ok("openjdk version \"11.0.2\" 2019-01-15"));
    r.bridge.start().unwrap();
    wait_state(&r.bridge, degraded("Java 11 is too old, 21 needed"));
    assert!(
        r.bridge
            .diagnose()
            .iter()
            .any(|d| d.code == DiagCode::JavaTooOld)
    );
}

#[test]
fn a_crashed_geyser_is_restarted_and_its_players_dropped() {
    let cfg = Config {
        xbox_enabled: false,
        ..config("crash")
    };
    let r = rig(cfg, true);
    r.spawner.script(
        "geyser-standalone",
        vec![
            FakeRun::exits(&[READY, JOIN], 1),
            FakeRun::hold(&["[10:05:00 INFO] Done (2s)! Run /geyser help for help!"]),
        ],
    );
    r.bridge.start().unwrap();
    wait_for("a restart", || r.bridge.status().restarts == 1);
    wait_state(&r.bridge, SessionState::Running { players: 0 });
    assert_eq!(r.spawner.spawn_count("geyser-standalone"), 2);
    let events = r.host.events();
    assert!(events.contains(&"join:.Steve_Jobs".to_string()));
    assert!(events.contains(&"left:.Steve_Jobs".to_string()));
    assert!(
        r.bridge
            .log(100)
            .iter()
            .any(|e| e.message.contains("exited with code 1"))
    );
}

#[test]
fn a_geyser_that_keeps_crashing_ends_up_degraded_with_a_diagnosis() {
    let cfg = Config {
        xbox_enabled: false,
        max_restarts: 1,
        ..config("loop")
    };
    let r = rig(cfg, true);
    r.spawner.script(
        "geyser-standalone",
        (0..4).map(|_| FakeRun::exits(&[], 3)).collect(),
    );
    r.bridge.start().unwrap();
    wait_for("giving up", || {
        matches!(r.bridge.status().geyser, CompanionState::GaveUp { .. })
    });
    assert!(matches!(
        r.bridge.status().state,
        SessionState::Degraded { .. }
    ));
    assert!(
        r.bridge
            .diagnose()
            .iter()
            .any(|d| d.code == DiagCode::CompanionCrashLoop)
    );
}

#[test]
fn java_server_and_bedrock_version_problems_come_from_geyser_logs() {
    let cfg = Config {
        xbox_enabled: false,
        ..config("logs")
    };
    let r = rig(cfg, true);
    r.spawner
        .script("geyser-standalone", vec![FakeRun::hold(&[READY])]);
    r.bridge.start().unwrap();
    wait_state(&r.bridge, SessionState::Running { players: 0 });
    r.spawner.send(
        "geyser-standalone",
        "[WARN] Outdated Bedrock client! This server supports the following Bedrock versions: 26.40 - 26.60",
    );
    r.spawner.send(
        "geyser-standalone",
        "[ERROR] Could not reach the Java Edition server! It is either not running or not accepting connections.",
    );
    wait_state(&r.bridge, degraded("The Java world is not reachable"));
    let codes: Vec<_> = r.bridge.diagnose().iter().map(|d| d.code).collect();
    assert!(codes.contains(&DiagCode::JavaServerUnreachable));
    assert!(codes.contains(&DiagCode::BedrockVersionIncompatible));
    r.spawner.send("geyser-standalone", JOIN);
    wait_state(&r.bridge, SessionState::Running { players: 1 });
    assert!(r.bridge.diagnose().is_empty());
}

#[test]
fn start_is_refused_when_disabled_or_invalid_and_idempotent_when_running() {
    let off = rig(
        Config {
            enabled: false,
            ..config("off")
        },
        true,
    );
    assert!(matches!(off.bridge.start(), Err(BridgeError::Disabled)));
    assert_eq!(off.bridge.status().state, SessionState::Off);
    let bad = rig(
        Config {
            java_port: 0,
            ..config("invalid")
        },
        true,
    );
    match bad.bridge.start() {
        Err(BridgeError::InvalidConfig(issues)) => assert_eq!(issues[0].field, "java_port"),
        other => panic!("unexpected {other:?}"),
    }
    let ok = rig(
        Config {
            xbox_enabled: false,
            ..config("twice")
        },
        true,
    );
    ok.spawner
        .script("geyser-standalone", vec![FakeRun::hold(&[READY])]);
    ok.bridge.start().unwrap();
    ok.bridge.start().unwrap();
    wait_state(&ok.bridge, SessionState::Running { players: 0 });
    assert_eq!(ok.spawner.spawn_count("geyser-standalone"), 1);
}

#[test]
fn the_bridge_can_be_started_again_after_a_stop() {
    let cfg = Config {
        xbox_enabled: false,
        ..config("again")
    };
    let r = rig(cfg, true);
    r.spawner.script(
        "geyser-standalone",
        vec![FakeRun::hold(&[READY]), FakeRun::hold(&[READY])],
    );
    r.bridge.start().unwrap();
    wait_state(&r.bridge, SessionState::Running { players: 0 });
    r.bridge.stop();
    assert_eq!(r.bridge.status().state, SessionState::Stopped);
    r.bridge.start().unwrap();
    wait_state(&r.bridge, SessionState::Running { players: 0 });
    assert_eq!(r.spawner.spawn_count("geyser-standalone"), 2);
}

#[test]
fn dropping_the_bridge_stops_its_processes() {
    let cfg = Config {
        xbox_enabled: false,
        ..config("drop")
    };
    let r = rig(cfg, true);
    r.spawner
        .script("geyser-standalone", vec![FakeRun::hold(&[READY])]);
    r.bridge.start().unwrap();
    wait_state(&r.bridge, SessionState::Running { players: 0 });
    let spawner = r.spawner.clone();
    drop(r);
    assert_eq!(spawner.stop_requests.load(Ordering::SeqCst), 1);
}

#[test]
fn floodgate_players_get_a_stable_identity_and_ping() {
    let r = rig(config("flood"), true);
    let data = BedrockData {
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
    };
    let p = r.bridge.register_floodgate_player(&data).unwrap();
    assert_eq!(p.java_name, ".Steve_Jobs");
    assert_eq!(
        p.uuid.as_deref(),
        Some("00000000-0000-0000-0009-01f57e9b1dd0")
    );
    assert_eq!(p.device_os, Some(7));
    assert!(r.bridge.set_player_ping(".Steve_Jobs", 80));
    let again = r.bridge.register_floodgate_player(&data).unwrap();
    assert_eq!(again.ping_ms, Some(80));
    assert_eq!(r.bridge.players().len(), 1);
    let bad = BedrockData {
        xuid: "nope".into(),
        ..data
    };
    assert!(r.bridge.register_floodgate_player(&bad).is_err());
}

#[test]
fn the_floodgate_key_is_created_once_and_reused() {
    let r = rig(config("key"), true);
    let a = r.bridge.floodgate_key().unwrap();
    let b = r.bridge.floodgate_key().unwrap();
    assert_eq!(a, b);
}

#[test]
fn a_missing_broadcaster_degrades_the_state_but_geyser_keeps_running() {
    let r = rig_with(config("nobroadcaster"), true, false);
    r.spawner
        .script("geyser-standalone", vec![FakeRun::hold(&[READY])]);
    r.bridge.start().unwrap();
    wait_state(
        &r.bridge,
        degraded("The Xbox broadcaster program is not installed"),
    );
    assert_eq!(r.bridge.status().geyser, CompanionState::Running);
    let codes: Vec<_> = r.bridge.diagnose().iter().map(|d| d.code).collect();
    assert_eq!(codes, [DiagCode::XboxBroadcasterMissing]);
    assert_eq!(r.spawner.spawn_count(XBOX), 0);
}

#[test]
fn the_broadcaster_command_line_and_config_follow_the_contract() {
    let r = rig(config("contract"), true);
    r.spawner
        .script("geyser-standalone", vec![FakeRun::hold(&[READY])]);
    r.spawner.script(XBOX, vec![FakeRun::hold(&[])]);
    r.bridge.start().unwrap();
    wait_for("the broadcaster to start", || {
        r.spawner.spawn_count(XBOX) == 1
    });
    let spec = r
        .spawner
        .spawned()
        .into_iter()
        .find(|s| s.args.iter().any(|a| a == XBOX_ARG_PROBE))
        .unwrap();
    assert!(spec.program.ends_with(companion::xbox_exe_name()));
    assert_eq!(spec.args[0], "--config");
    assert_eq!(spec.args[2], "--data-dir");
    let toml = std::fs::read_to_string(&spec.args[1]).unwrap();
    assert!(toml.contains("[target]\nhost = \"127.0.0.1\"\nport = 19132\nquery = true\n"));
    let yaml = std::fs::read_to_string(r.bridge.config().geyser_dir().join("config.yml")).unwrap();
    assert!(yaml.contains("transport: \"nethernet\""));
    r.bridge.stop();
}

const XBOX_ARG_PROBE: &str = "--data-dir";

#[test]
fn failed_relayed_joins_and_a_blocked_nat_are_diagnosed_from_broadcaster_events() {
    let r = rig(config("joins"), true);
    r.spawner
        .script("geyser-standalone", vec![FakeRun::hold(&[READY])]);
    r.spawner.script(
        XBOX,
        vec![FakeRun::hold(&[
            r#"{"event":"signed_in","gamertag":"HostTag","xuid":"1"}"#,
            r#"{"event":"session_published","version":"26.50"}"#,
        ])],
    );
    r.bridge.start().unwrap();
    wait_state(&r.bridge, SessionState::Running { players: 0 });
    let codes = |r: &Rig| -> Vec<DiagCode> { r.bridge.diagnose().iter().map(|d| d.code).collect() };
    assert!(codes(&r).is_empty());
    wait_for("the broadcaster to run", || {
        r.spawner.spawn_count(XBOX) == 1
    });
    assert!(r.spawner.send(XBOX, r#"{"event":"join_offer_received"}"#));
    r.spawner.send(XBOX, r#"{"event":"join_answered"}"#);
    r.spawner.send(XBOX, r#"{"event":"join_answered"}"#);
    wait_for("the NAT hint", || codes(&r) == [DiagCode::NatProblem]);
    for _ in 0..3 {
        r.spawner
            .send(XBOX, r#"{"event":"join_failed","reason":"timeout"}"#);
    }
    wait_for("the join failure", || {
        codes(&r).contains(&DiagCode::JoinFailed)
    });
    r.spawner.send(
        XBOX,
        r#"{"event":"signaling_target_unreachable","reason":"connection refused"}"#,
    );
    wait_for("the signaling diagnosis", || {
        codes(&r).contains(&DiagCode::SignalingUnreachable)
    });
    assert_eq!(
        r.bridge.status().xbox_bedrock_version.as_deref(),
        Some("26.50")
    );
}

#[test]
fn an_unusable_account_stops_the_broadcaster_for_good_and_age_verification_is_shown() {
    let r = rig(config("account"), true);
    r.spawner
        .script("geyser-standalone", vec![FakeRun::hold(&[READY])]);
    r.spawner.script(
        XBOX,
        (0..3)
            .map(|_| {
                FakeRun::exits(
                    &[r#"{"event":"session_error","reason":"account requires age verification"}"#],
                    4,
                )
            })
            .collect(),
    );
    r.bridge.start().unwrap();
    wait_for("giving up", || {
        matches!(r.bridge.status().xbox, CompanionState::GaveUp { .. })
    });
    assert_eq!(r.spawner.spawn_count(XBOX), 1);
    assert!(
        r.bridge
            .diagnose()
            .iter()
            .any(|d| d.code == DiagCode::XboxAgeVerification)
    );
}

#[test]
fn sign_in_runs_the_broadcaster_with_setup_and_surfaces_the_code() {
    let r = rig(config("setup"), true);
    r.spawner.script(
        "--setup",
        vec![FakeRun::exits(
            &[
                PROMPT,
                r#"{"event":"signed_in","gamertag":"HostTag","xuid":"1"}"#,
            ],
            0,
        )],
    );
    r.bridge.xbox_sign_in().unwrap();
    let spec = r.spawner.spawned().pop().unwrap();
    assert_eq!(spec.args.last().map(String::as_str), Some("--setup"));
    let st = r.bridge.status();
    assert_eq!(st.xbox_gamertag.as_deref(), Some("HostTag"));
    r.spawner.script("--setup", vec![FakeRun::exits(&[], 3)]);
    assert!(matches!(
        r.bridge.xbox_sign_in(),
        Err(SignInError::Failed { code: 3 })
    ));
    let off = rig(
        Config {
            xbox_enabled: false,
            ..config("setup-off")
        },
        true,
    );
    assert!(matches!(
        off.bridge.xbox_sign_in(),
        Err(SignInError::Disabled)
    ));
}
