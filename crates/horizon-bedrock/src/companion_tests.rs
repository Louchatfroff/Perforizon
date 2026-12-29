use super::*;
use crate::fakes::{
    FakeDownloader, FakeEnv, FakeRun, FakeSpawner, GEYSER_VERSIONS, set_geyser_addresses,
};
use crate::secret::{SecretStore, scratch_dir};
use std::sync::Mutex;

const GEYSER_SHA: &str = "e17515bc4d3bba3bed51bf1ca3cb79038c7fce9fdbefed353617015ca5634c89";

fn geyser_meta(sha: &str) -> String {
    format!(
        r#"{{"project_id":"geyser","version":"2.12.1","build":1317,"downloads":{{"bungeecord":{{"name":"x","sha256":"00"}},"standalone":{{"name":"Geyser-Standalone.jar","sha256":"{sha}"}}}}}}"#
    )
}

fn geyser_dl(sha: &str, bytes: &[u8]) -> FakeDownloader {
    set_geyser_addresses();
    let dl = FakeDownloader::default();
    dl.with_text(&geyser_build_url(GEYSER_VERSIONS), &geyser_meta(sha));
    dl.with_file(&geyser_download_url(GEYSER_VERSIONS, "2.12.1", 1317), bytes);
    dl
}

#[test]
fn geyser_urls_follow_the_given_address() {
    assert_eq!(
        geyser_build_url("https://geyser.test/v"),
        "https://geyser.test/v/latest/builds/latest"
    );
    assert_eq!(
        geyser_download_url("https://geyser.test/v", "2.12.1", 1317),
        "https://geyser.test/v/2.12.1/builds/1317/downloads/standalone"
    );
}

#[test]
fn java_is_found_in_the_configured_path_then_java_home_then_path() {
    let env = FakeEnv::default();
    assert_eq!(find_java(None, &env), None);
    let on_path = env.with_java_on_path();
    assert_eq!(find_java(None, &env), Some(on_path));
    let home_java = Path::new("jdk").join("bin").join(java_exe_name());
    env.with_var("JAVA_HOME", "jdk");
    env.with_file(&home_java);
    assert_eq!(find_java(None, &env), Some(home_java));
    let custom = PathBuf::from("custom-java");
    assert_eq!(find_java(Some(&custom), &env), None);
    env.with_file(&custom);
    assert_eq!(find_java(Some(&custom), &env), Some(custom));
}

#[test]
fn java_versions_are_parsed() {
    let cases = [
        ("openjdk version \"21.0.13.1\" 2026-11-17 LTS", Some(21)),
        ("java version \"1.8.0_392\"\nJava(TM) SE", Some(8)),
        ("openjdk version \"17-ea\" 2026-09-15", Some(17)),
        ("openjdk version \"25\" 2027-09-16", Some(25)),
        ("command not found", None),
    ];
    for (text, want) in cases {
        assert_eq!(parse_java_major(text), want, "{text}");
    }
}

#[test]
fn metadata_parsers_read_the_real_api_shapes() {
    let b = parse_geyser_build(&geyser_meta("ABCDEF")).unwrap();
    assert_eq!(
        (b.version.as_str(), b.build, b.sha256.as_str()),
        ("2.12.1", 1317, "abcdef")
    );
    assert!(parse_geyser_build("{}").is_err());
}

#[test]
fn geyser_jar_is_downloaded_verified_and_cached() {
    let dir = scratch_dir("jar");
    let dl = geyser_dl(GEYSER_SHA, b"geyser-jar-bytes");
    let jar = ensure_geyser_jar(&dl, &dir).unwrap();
    assert_eq!(jar.version, "2.12.1-1317");
    assert!(jar.note.is_none());
    assert_eq!(std::fs::read(&jar.path).unwrap(), b"geyser-jar-bytes");
    assert!(!jar.path.with_extension("part").exists());
    let count = |dl: &FakeDownloader| {
        dl.calls()
            .iter()
            .filter(|c| c.ends_with("/standalone"))
            .count()
    };
    let before = count(&dl);
    ensure_geyser_jar(&dl, &dir).unwrap();
    assert_eq!(before, count(&dl));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_checksum_mismatch_is_rejected_and_leaves_no_jar() {
    let dir = scratch_dir("badsum");
    let dl = geyser_dl(GEYSER_SHA, b"other-bytes");
    let err = ensure_geyser_jar(&dl, &dir).unwrap_err();
    assert_eq!(err.kind, PrepErrorKind::Download);
    assert!(err.message.contains("checksum mismatch"));
    assert!(newest_cached(&dir, GEYSER_JAR_PREFIX).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_corrupted_cached_jar_is_downloaded_again() {
    let dir = scratch_dir("corrupt");
    let dl = geyser_dl(GEYSER_SHA, b"geyser-jar-bytes");
    let jar = ensure_geyser_jar(&dl, &dir).unwrap();
    std::fs::write(&jar.path, b"truncated").unwrap();
    let again = ensure_geyser_jar(&dl, &dir).unwrap();
    assert_eq!(std::fs::read(again.path).unwrap(), b"geyser-jar-bytes");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn offline_start_falls_back_to_the_newest_cached_jar() {
    let dir = scratch_dir("offline");
    std::fs::write(dir.join("geyser-standalone-2.12.0-1200.jar"), b"old").unwrap();
    std::fs::write(dir.join("geyser-standalone-2.12.1-1317.jar"), b"new").unwrap();
    std::fs::write(dir.join("geyser-standalone-2.9.0-999.jar"), b"older").unwrap();
    let dl = FakeDownloader::default();
    let jar = ensure_geyser_jar(&dl, &dir).unwrap();
    assert!(jar.path.ends_with("geyser-standalone-2.12.1-1317.jar"));
    assert!(jar.note.unwrap().contains("cached jar"));
    let empty = scratch_dir("offline-empty");
    assert_eq!(
        ensure_geyser_jar(&dl, &empty).unwrap_err().kind,
        PrepErrorKind::Download
    );
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(empty);
}

fn services(env: FakeEnv, spawner: FakeSpawner, dl: FakeDownloader) -> Services {
    Services {
        spawner: Arc::new(spawner),
        downloader: Arc::new(dl),
        env: Arc::new(env),
    }
}

fn test_config(tag: &str) -> Config {
    Config {
        enabled: true,
        data_dir: scratch_dir(tag),
        ..Config::default()
    }
}

#[test]
fn geyser_preparation_writes_config_key_and_a_low_priority_command() {
    let cfg = test_config("prep");
    let env = FakeEnv::default();
    let java = env.with_java_on_path();
    let svc = services(
        env,
        FakeSpawner::default(),
        geyser_dl(GEYSER_SHA, b"geyser-jar-bytes"),
    );
    let prepared = prepare_geyser(&cfg, &svc).unwrap();
    assert_eq!(prepared.spec.program, java);
    assert!(prepared.spec.low_priority);
    assert_eq!(prepared.spec.cwd, cfg.geyser_dir());
    assert_eq!(
        prepared.spec.stop_command.as_deref(),
        Some(GEYSER_STOP_COMMAND)
    );
    let args = prepared.spec.args.join(" ");
    assert!(
        args.contains("-Xmx512M") && args.contains("--nogui -c config.yml"),
        "{args}"
    );
    let yaml = std::fs::read_to_string(cfg.geyser_dir().join("config.yml")).unwrap();
    assert_eq!(yaml, cfg.geyser_config_yaml());
    assert_eq!(std::fs::read(cfg.floodgate_key_path()).unwrap().len(), 16);
    let key = FloodgateKey::from_file(&cfg.floodgate_key_path()).unwrap();
    assert_eq!(
        ensure_floodgate_key(&cfg.floodgate_key_path()).unwrap(),
        key
    );
    let _ = std::fs::remove_dir_all(&cfg.data_dir);
}

#[test]
fn preparation_reports_missing_and_old_java_and_bad_config() {
    let cfg = test_config("prep-err");
    let svc = services(
        FakeEnv::default(),
        FakeSpawner::default(),
        FakeDownloader::default(),
    );
    assert_eq!(
        prepare_geyser(&cfg, &svc).unwrap_err().kind,
        PrepErrorKind::NoJava
    );
    let env = FakeEnv::default();
    env.with_java_on_path();
    let spawner = FakeSpawner::default();
    spawner.set_java_output(Ok("openjdk version \"11.0.2\" 2019-01-15"));
    let svc = services(env, spawner, FakeDownloader::default());
    assert_eq!(
        prepare_geyser(&cfg, &svc).unwrap_err().kind,
        PrepErrorKind::JavaTooOld { major: 11 }
    );
    let bad = Config {
        java_port: 0,
        ..cfg.clone()
    };
    assert_eq!(
        prepare_geyser(&bad, &svc).unwrap_err().kind,
        PrepErrorKind::Config
    );
    let _ = std::fs::remove_dir_all(&cfg.data_dir);
}

#[test]
fn the_broadcaster_is_found_configured_then_next_to_the_game_then_in_the_data_dir() {
    let cfg = test_config("find-xbox");
    let env = FakeEnv::default();
    assert_eq!(
        find_xbox_exe(&cfg, &env).unwrap_err().kind,
        PrepErrorKind::NoBroadcaster
    );
    let in_data = cfg.data_dir.join(xbox_exe_name());
    env.with_file(&in_data);
    assert_eq!(find_xbox_exe(&cfg, &env).unwrap(), in_data);
    let next_to_game = env.with_broadcaster_next_to_game();
    assert_eq!(find_xbox_exe(&cfg, &env).unwrap(), next_to_game);
    let custom = PathBuf::from("elsewhere").join("broadcast.exe");
    let with_custom = Config {
        xbox_exe: Some(custom.clone()),
        ..cfg.clone()
    };
    assert_eq!(
        find_xbox_exe(&with_custom, &env).unwrap_err().kind,
        PrepErrorKind::Config
    );
    env.with_file(&custom);
    assert_eq!(find_xbox_exe(&with_custom, &env).unwrap(), custom);
}

#[test]
fn xbox_preparation_writes_the_toml_restores_tokens_and_builds_the_command_line() {
    let cfg = test_config("prep-xbox");
    let env = FakeEnv::default();
    let exe = env.with_broadcaster_next_to_game();
    let svc = services(env, FakeSpawner::default(), FakeDownloader::default());
    let store = crate::secret::MemorySecretStore::default();
    store.put(secret::XBOX_CACHE_SECRET, b"{\"t\":1}").unwrap();
    let prepared = prepare_xbox(&cfg, &svc, Some(&store)).unwrap();
    let spec = &prepared.spec;
    assert_eq!(spec.program, std::path::absolute(&exe).unwrap());
    assert!(spec.stop_command.is_none() && spec.low_priority);
    assert_eq!(spec.args[0], "--config");
    assert!(spec.args[1].ends_with("config.toml"));
    assert_eq!(spec.args[2], "--data-dir");
    assert_eq!(spec.args.len(), 4);
    assert_eq!(
        std::fs::read_to_string(cfg.xbox_dir().join("config.toml")).unwrap(),
        cfg.xbox_config_toml()
    );
    assert_eq!(
        std::fs::read(cfg.xbox_dir().join(secret::XBOX_CACHE_FILE)).unwrap(),
        b"{\"t\":1}"
    );
    let setup = prepare_xbox_setup(&cfg, &svc, None).unwrap();
    assert_eq!(setup.spec.args.last().map(String::as_str), Some("--setup"));
    let _ = std::fs::remove_dir_all(&cfg.data_dir);
}

#[test]
fn a_missing_broadcaster_is_not_retried() {
    let cfg = test_config("prep-xbox-missing");
    let svc = services(
        FakeEnv::default(),
        FakeSpawner::default(),
        FakeDownloader::default(),
    );
    let err = prepare_xbox(&cfg, &svc, None).unwrap_err();
    assert_eq!(err.kind, PrepErrorKind::NoBroadcaster);
    assert!(!err.retryable());
    let _ = std::fs::remove_dir_all(&cfg.data_dir);
}

#[test]
fn backoff_doubles_and_is_capped() {
    let p = Policy {
        max_restarts: 5,
        initial_backoff_ms: 2_000,
        max_backoff_ms: 10_000,
        stable_after_ms: 0,
        stop_timeout_ms: 0,
        poll_ms: 1,
    };
    let waits: Vec<u64> = (1..=5).map(|a| p.backoff(a)).collect();
    assert_eq!(waits, [2_000, 4_000, 8_000, 10_000, 10_000]);
    assert_eq!(p.backoff(200), 10_000);
}

#[derive(Default)]
struct Collect(Mutex<Vec<SupervisorMsg>>);

impl MsgSink for Collect {
    fn msg(&self, _source: Source, msg: SupervisorMsg) {
        self.0.lock().unwrap().push(msg);
    }
}

impl Collect {
    fn all(&self) -> Vec<SupervisorMsg> {
        self.0.lock().unwrap().clone()
    }
}

fn fast_policy(max_restarts: u32) -> Policy {
    Policy {
        max_restarts,
        initial_backoff_ms: 2,
        max_backoff_ms: 8,
        stable_after_ms: 60_000,
        stop_timeout_ms: 150,
        poll_ms: 2,
    }
}

fn prepared_ok() -> PrepareFn {
    Box::new(|| {
        Ok(Prepared {
            spec: ProcessSpec {
                program: PathBuf::from("java"),
                args: vec!["-jar".into(), "fake.jar".into()],
                cwd: PathBuf::from("."),
                stop_command: Some("stop".into()),
                low_priority: true,
            },
            java: JavaStatus::Found { major: 21 },
            jar_version: "1".into(),
            note: None,
        })
    })
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn run_supervisor(
    spawner: Arc<FakeSpawner>,
    sink: Arc<Collect>,
    prepare: PrepareFn,
    max_restarts: u32,
) -> (Arc<AtomicBool>, JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let handle = spawn_supervisor(Supervise {
        source: Source::Geyser,
        prepare,
        after_exit: None,
        gate: None,
        fatal_exits: &[],
        spawner,
        sink,
        stop: stop.clone(),
        policy: fast_policy(max_restarts),
    });
    (stop, handle)
}

#[test]
fn a_crashing_process_is_restarted_with_backoff_then_runs() {
    let spawner = Arc::new(FakeSpawner::default());
    spawner.script(
        "fake.jar",
        vec![
            FakeRun::exits(&["boom"], 1),
            FakeRun::exits(&[], 2),
            FakeRun::hold(&["Done (1s)!"]),
        ],
    );
    let sink = Arc::new(Collect::default());
    let (stop, handle) = run_supervisor(spawner.clone(), sink.clone(), prepared_ok(), 5);
    wait_for("third start", || spawner.spawn_count("fake.jar") == 3);
    wait_for("ready line", || {
        sink.all()
            .contains(&SupervisorMsg::Line("Done (1s)!".into()))
    });
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let msgs = sink.all();
    assert!(msgs.contains(&SupervisorMsg::Line("boom".into())));
    assert!(msgs.contains(&SupervisorMsg::Exited { code: 1 }));
    assert!(msgs.contains(&SupervisorMsg::Exited { code: 2 }));
    let waits: Vec<u64> = msgs
        .iter()
        .filter_map(|m| match m {
            SupervisorMsg::Retrying { wait_ms, .. } => Some(*wait_ms),
            _ => None,
        })
        .collect();
    assert_eq!(waits, [2, 4]);
    assert_eq!(msgs.last(), Some(&SupervisorMsg::Stopped));
    assert_eq!(spawner.stop_requests.load(Ordering::SeqCst), 1);
    assert_eq!(spawner.kills.load(Ordering::SeqCst), 0);
}

#[test]
fn the_supervisor_gives_up_after_the_restart_budget() {
    let spawner = Arc::new(FakeSpawner::default());
    spawner.script(
        "fake.jar",
        (0..10).map(|_| FakeRun::exits(&[], 1)).collect(),
    );
    let sink = Arc::new(Collect::default());
    let (_stop, handle) = run_supervisor(spawner.clone(), sink.clone(), prepared_ok(), 2);
    handle.join().unwrap();
    assert_eq!(spawner.spawn_count("fake.jar"), 3);
    match sink.all().last() {
        Some(SupervisorMsg::GaveUp(r)) => {
            assert!(r.contains("2 restarts") && r.contains("code 1"), "{r}")
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_process_that_ignores_the_stop_command_is_killed_after_the_timeout() {
    let spawner = Arc::new(FakeSpawner::default());
    spawner.script("fake.jar", vec![FakeRun::stubborn(&["running"])]);
    let sink = Arc::new(Collect::default());
    let (stop, handle) = run_supervisor(spawner.clone(), sink.clone(), prepared_ok(), 1);
    wait_for("running line", || {
        sink.all().contains(&SupervisorMsg::Line("running".into()))
    });
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    assert_eq!(spawner.stop_requests.load(Ordering::SeqCst), 1);
    assert_eq!(spawner.kills.load(Ordering::SeqCst), 1);
    assert_eq!(sink.all().last(), Some(&SupervisorMsg::Stopped));
}

#[test]
fn non_retryable_preparation_failures_stop_at_once_retryable_ones_back_off() {
    let spawner = Arc::new(FakeSpawner::default());
    let sink = Arc::new(Collect::default());
    let prep: PrepareFn = Box::new(|| Err(PrepError::new(PrepErrorKind::NoJava, "no java")));
    let (_s, h) = run_supervisor(spawner.clone(), sink.clone(), prep, 5);
    h.join().unwrap();
    let msgs = sink.all();
    assert_eq!(msgs.len(), 3);
    assert!(matches!(msgs[2], SupervisorMsg::GaveUp(_)));
    assert_eq!(spawner.spawned().len(), 0);

    let sink = Arc::new(Collect::default());
    let calls = Arc::new(Mutex::new(0));
    let c = calls.clone();
    let prep: PrepareFn = Box::new(move || {
        let mut n = c.lock().unwrap();
        *n += 1;
        if *n < 3 {
            Err(PrepError::new(PrepErrorKind::Download, "offline"))
        } else {
            prepared_ok()()
        }
    });
    let (stop, h) = run_supervisor(spawner.clone(), sink.clone(), prep, 5);
    wait_for("spawn after retries", || {
        spawner.spawn_count("fake.jar") == 1
    });
    stop.store(true, Ordering::SeqCst);
    h.join().unwrap();
    let failures = sink
        .all()
        .iter()
        .filter(|m| matches!(m, SupervisorMsg::PrepareFailed(_)))
        .count();
    assert_eq!(failures, 2);
}

#[test]
fn the_gate_delays_the_start_and_times_out() {
    let spawner = Arc::new(FakeSpawner::default());
    let sink = Arc::new(Collect::default());
    let open = Arc::new(AtomicBool::new(false));
    let o = open.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let handle = spawn_supervisor(Supervise {
        source: Source::Xbox,
        prepare: prepared_ok(),
        after_exit: None,
        gate: Some((Box::new(move || o.load(Ordering::SeqCst)), 5_000)),
        fatal_exits: &[],
        spawner: spawner.clone(),
        sink: sink.clone(),
        stop: stop.clone(),
        policy: fast_policy(1),
    });
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(spawner.spawned().len(), 0);
    open.store(true, Ordering::SeqCst);
    wait_for("start after the gate opens", || {
        spawner.spawned().len() == 1
    });
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();

    let sink2 = Arc::new(Collect::default());
    let stop2 = Arc::new(AtomicBool::new(false));
    let handle = spawn_supervisor(Supervise {
        source: Source::Xbox,
        prepare: prepared_ok(),
        after_exit: None,
        gate: Some((Box::new(|| false), 20)),
        fatal_exits: &[],
        spawner: spawner.clone(),
        sink: sink2.clone(),
        stop: stop2.clone(),
        policy: fast_policy(0),
    });
    wait_for("gate timeout", || {
        sink2.all().contains(&SupervisorMsg::GateTimedOut)
    });
    wait_for("second start", || spawner.spawned().len() == 2);
    stop2.store(true, Ordering::SeqCst);
    handle.join().unwrap();
}

#[test]
fn a_fatal_exit_code_ends_supervision_without_restarts() {
    let spawner = Arc::new(FakeSpawner::default());
    spawner.script("fake.jar", (0..4).map(|_| FakeRun::exits(&[], 4)).collect());
    let sink = Arc::new(Collect::default());
    let stop = Arc::new(AtomicBool::new(false));
    let handle = spawn_supervisor(Supervise {
        source: Source::Xbox,
        prepare: prepared_ok(),
        after_exit: None,
        gate: None,
        fatal_exits: &[(4, "account unusable")],
        spawner: spawner.clone(),
        sink: sink.clone(),
        stop,
        policy: fast_policy(5),
    });
    handle.join().unwrap();
    assert_eq!(spawner.spawn_count("fake.jar"), 1);
    match sink.all().last() {
        Some(SupervisorMsg::GaveUp(r)) => assert!(r.contains("code 4") && r.contains("unusable")),
        other => panic!("unexpected {other:?}"),
    }
}
