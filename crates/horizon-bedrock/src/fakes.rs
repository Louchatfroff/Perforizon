use crate::companion::{Downloader, Env, ProcessHandle, ProcessSpec, Spawner};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub const GEYSER_VERSIONS: &str = "https://geyser.test/versions";

pub fn set_geyser_addresses() {
    crate::set_addresses(crate::Addresses {
        geyser_versions: GEYSER_VERSIONS,
        geyser_skins: "https://geyser.test/skin/",
    });
}

pub const JAVA_21_OUTPUT: &str = "openjdk version \"21.0.13.1\" 2026-11-17 LTS\nOpenJDK Runtime Environment Temurin-21.0.13.1+2 (build 21.0.13.1+2-LTS)\n";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, Default)]
pub struct FakeRun {
    pub lines: Vec<String>,
    pub exit_code: Option<i32>,
    pub ignores_stop: bool,
}

impl FakeRun {
    pub fn hold(lines: &[&str]) -> FakeRun {
        FakeRun {
            lines: lines.iter().map(|s| s.to_string()).collect(),
            exit_code: None,
            ignores_stop: false,
        }
    }

    pub fn exits(lines: &[&str], code: i32) -> FakeRun {
        FakeRun {
            exit_code: Some(code),
            ..FakeRun::hold(lines)
        }
    }

    pub fn stubborn(lines: &[&str]) -> FakeRun {
        FakeRun {
            ignores_stop: true,
            ..FakeRun::hold(lines)
        }
    }
}

pub struct FakeSpawner {
    scripts: Mutex<Vec<(String, VecDeque<FakeRun>)>>,
    spawned: Mutex<Vec<ProcessSpec>>,
    senders: Mutex<Vec<(String, Sender<String>)>>,
    java_output: Mutex<Result<String, String>>,
    pub stop_requests: Arc<AtomicU32>,
    pub kills: Arc<AtomicU32>,
}

impl Default for FakeSpawner {
    fn default() -> Self {
        FakeSpawner {
            scripts: Mutex::new(Vec::new()),
            spawned: Mutex::new(Vec::new()),
            senders: Mutex::new(Vec::new()),
            java_output: Mutex::new(Ok(JAVA_21_OUTPUT.to_string())),
            stop_requests: Arc::new(AtomicU32::new(0)),
            kills: Arc::new(AtomicU32::new(0)),
        }
    }
}

impl FakeSpawner {
    pub fn script(&self, key: &str, runs: Vec<FakeRun>) {
        lock(&self.scripts).push((key.to_string(), runs.into()));
    }

    pub fn set_java_output(&self, out: Result<&str, &str>) {
        *lock(&self.java_output) = out.map(str::to_string).map_err(str::to_string);
    }

    pub fn spawned(&self) -> Vec<ProcessSpec> {
        lock(&self.spawned).clone()
    }

    pub fn spawn_count(&self, key: &str) -> usize {
        lock(&self.spawned)
            .iter()
            .filter(|s| s.args.join(" ").contains(key))
            .count()
    }

    pub fn send(&self, key: &str, line: &str) -> bool {
        let senders = lock(&self.senders);
        match senders.iter().rev().find(|(k, _)| k.contains(key)) {
            Some((_, tx)) => tx.send(line.to_string()).is_ok(),
            None => false,
        }
    }
}

struct FakeHandle {
    rx: Option<Receiver<String>>,
    scripted_exit: Option<i32>,
    ignores_stop: bool,
    stop_asked: bool,
    exited: Option<i32>,
    stop_requests: Arc<AtomicU32>,
    kills: Arc<AtomicU32>,
}

impl ProcessHandle for FakeHandle {
    fn take_lines(&mut self) -> Receiver<String> {
        self.rx.take().unwrap_or_else(|| mpsc::channel().1)
    }

    fn try_wait(&mut self) -> io::Result<Option<i32>> {
        if self.exited.is_none() {
            if let Some(c) = self.scripted_exit {
                self.exited = Some(c);
            } else if self.stop_asked && !self.ignores_stop {
                self.exited = Some(0);
            }
        }
        Ok(self.exited)
    }

    fn request_stop(&mut self) {
        self.stop_asked = true;
        self.stop_requests.fetch_add(1, Ordering::SeqCst);
    }

    fn kill(&mut self) {
        self.exited = Some(-1);
        self.kills.fetch_add(1, Ordering::SeqCst);
    }

    fn id(&self) -> Option<u32> {
        Some(4242)
    }
}

impl Spawner for FakeSpawner {
    fn spawn(&self, spec: &ProcessSpec) -> io::Result<Box<dyn ProcessHandle>> {
        let joined = spec.args.join(" ");
        let run = {
            let mut scripts = lock(&self.scripts);
            scripts
                .iter_mut()
                .find(|(k, q)| joined.contains(k.as_str()) && !q.is_empty())
                .and_then(|(_, q)| q.pop_front())
                .unwrap_or_default()
        };
        lock(&self.spawned).push(spec.clone());
        let (tx, rx) = mpsc::channel();
        for l in &run.lines {
            let _ = tx.send(l.clone());
        }
        lock(&self.senders).push((joined, tx));
        Ok(Box::new(FakeHandle {
            rx: Some(rx),
            scripted_exit: run.exit_code,
            ignores_stop: run.ignores_stop,
            stop_asked: false,
            exited: None,
            stop_requests: self.stop_requests.clone(),
            kills: self.kills.clone(),
        }))
    }

    fn capture(&self, _program: &Path, _args: &[&str]) -> io::Result<String> {
        lock(&self.java_output).clone().map_err(io::Error::other)
    }
}

#[derive(Default)]
pub struct FakeDownloader {
    texts: Mutex<HashMap<String, String>>,
    files: Mutex<HashMap<String, Vec<u8>>>,
    calls: Mutex<Vec<String>>,
}

impl FakeDownloader {
    pub fn with_text(&self, url: &str, body: &str) {
        lock(&self.texts).insert(url.to_string(), body.to_string());
    }

    pub fn with_file(&self, url: &str, bytes: &[u8]) {
        lock(&self.files).insert(url.to_string(), bytes.to_vec());
    }

    pub fn remove_text(&self, url: &str) {
        lock(&self.texts).remove(url);
    }

    pub fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }
}

impl Downloader for FakeDownloader {
    fn get_text(&self, url: &str) -> Result<String, String> {
        lock(&self.calls).push(url.to_string());
        lock(&self.texts)
            .get(url)
            .cloned()
            .ok_or_else(|| format!("{url}: 404"))
    }

    fn download(&self, url: &str, dest: &Path) -> Result<(), String> {
        lock(&self.calls).push(url.to_string());
        let bytes = lock(&self.files)
            .get(url)
            .cloned()
            .ok_or_else(|| format!("{url}: 404"))?;
        std::fs::write(dest, bytes).map_err(|e| e.to_string())
    }
}

#[derive(Default)]
pub struct FakeEnv {
    vars: Mutex<HashMap<String, String>>,
    files: Mutex<HashSet<PathBuf>>,
    exe_dir: Mutex<Option<PathBuf>>,
}

impl FakeEnv {
    pub fn with_var(&self, k: &str, v: &str) {
        lock(&self.vars).insert(k.to_string(), v.to_string());
    }

    pub fn with_file(&self, p: &Path) {
        lock(&self.files).insert(p.to_path_buf());
    }

    pub fn with_exe_dir(&self, dir: &Path) {
        *lock(&self.exe_dir) = Some(dir.to_path_buf());
    }

    pub fn with_broadcaster_next_to_game(&self) -> PathBuf {
        let dir = PathBuf::from("fake-game");
        let exe = dir.join(crate::companion::xbox_exe_name());
        self.with_exe_dir(&dir);
        self.with_file(&exe);
        exe
    }

    pub fn with_java_on_path(&self) -> PathBuf {
        let dir = PathBuf::from("fake-bin");
        let java = dir.join(crate::companion::java_exe_name());
        self.with_var("PATH", &dir.to_string_lossy());
        self.with_file(&java);
        java
    }
}

impl Env for FakeEnv {
    fn var(&self, name: &str) -> Option<String> {
        lock(&self.vars).get(name).cloned()
    }

    fn is_file(&self, path: &Path) -> bool {
        lock(&self.files).contains(path)
    }

    fn exe_dir(&self) -> Option<PathBuf> {
        lock(&self.exe_dir).clone()
    }
}
