// Copyright (C) rtm516 and other MCXboxBroadcast contributors (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! Clock, shutdown signal, backoff and the JSON-lines log. Part of perforizon-xbox-broadcast, GPL-3.0-only.

use serde_json::{json, Map, Value};
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Shared stop flag whose waiters wake immediately.
#[derive(Default)]
pub struct Shutdown {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl Shutdown {
    pub fn new() -> Arc<Shutdown> {
        Arc::new(Shutdown::default())
    }
    pub fn request(&self) {
        *self.flag.lock().unwrap() = true;
        self.cv.notify_all();
    }
    pub fn is_set(&self) -> bool {
        *self.flag.lock().unwrap()
    }
    /// Sleeps up to `d`; returns true if shutdown was requested.
    pub fn wait(&self, d: Duration) -> bool {
        let g = self.flag.lock().unwrap();
        let (g, _) = self.cv.wait_timeout_while(g, d, |s| !*s).unwrap();
        *g
    }
}

pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
    /// Returns false when a shutdown interrupted the sleep.
    fn sleep(&self, secs: u64) -> bool;
}

pub struct SystemClock(pub Arc<Shutdown>);

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
    fn sleep(&self, secs: u64) -> bool {
        !self.0.wait(Duration::from_secs(secs))
    }
}

#[cfg(test)]
pub struct FakeClock {
    pub t: Mutex<i64>,
    pub sleeps: Mutex<Vec<u64>>,
}

#[cfg(test)]
impl FakeClock {
    pub fn new(t: i64) -> Arc<FakeClock> {
        Arc::new(FakeClock {
            t: Mutex::new(t),
            sleeps: Mutex::new(vec![]),
        })
    }
    pub fn advance(&self, s: i64) {
        *self.t.lock().unwrap() += s;
    }
}

#[cfg(test)]
impl Clock for FakeClock {
    fn now(&self) -> i64 {
        *self.t.lock().unwrap()
    }
    fn sleep(&self, secs: u64) -> bool {
        self.sleeps.lock().unwrap().push(secs);
        *self.t.lock().unwrap() += secs as i64;
        true
    }
}

/// Exponential backoff: base, 2*base, ... capped at `max`.
pub struct Backoff {
    base: u64,
    max: u64,
    cur: u64,
}

impl Backoff {
    pub fn new(base: u64, max: u64) -> Self {
        Backoff {
            base,
            max,
            cur: base,
        }
    }
    pub fn next_delay(&mut self) -> u64 {
        let d = self.cur;
        self.cur = (self.cur * 2).min(self.max);
        d
    }
    pub fn reset(&mut self) {
        self.cur = self.base;
    }
}

/// JSON-lines logger. One object per line on the sink (stdout in production).
/// Only values the code passes explicitly are written, so tokens never reach it.
pub struct Log {
    out: Mutex<Box<dyn Write + Send>>,
    pub debug: bool,
    clock: Arc<dyn Clock>,
}

impl Log {
    pub fn new(out: Box<dyn Write + Send>, debug: bool, clock: Arc<dyn Clock>) -> Arc<Log> {
        Arc::new(Log {
            out: Mutex::new(out),
            debug,
            clock,
        })
    }
    pub fn event(&self, name: &str, fields: Value) {
        let mut m = Map::new();
        m.insert("ts".into(), json!(self.clock.now()));
        m.insert("event".into(), json!(name));
        if let Value::Object(f) = fields {
            m.extend(f);
        }
        let mut o = self.out.lock().unwrap();
        let _ = writeln!(o, "{}", Value::Object(m));
        let _ = o.flush();
    }
    pub fn msg(&self, level: &str, text: &str) {
        if level == "debug" && !self.debug {
            return;
        }
        self.event("log", json!({"level": level, "msg": text}));
    }
    pub fn info(&self, t: &str) {
        self.msg("info", t)
    }
    pub fn warn(&self, t: &str) {
        self.msg("warn", t)
    }
    pub fn debug(&self, t: &str) {
        self.msg("debug", t)
    }
}

#[cfg(test)]
pub struct Sink(pub Arc<Mutex<Vec<u8>>>);

#[cfg(test)]
impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
pub fn test_log(clock: Arc<dyn Clock>) -> (Arc<Log>, Arc<Mutex<Vec<u8>>>) {
    let buf = Arc::new(Mutex::new(vec![]));
    (Log::new(Box::new(Sink(buf.clone())), true, clock), buf)
}

#[cfg(test)]
pub fn events(buf: &Arc<Mutex<Vec<u8>>>) -> Vec<Value> {
    let s = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
    s.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_and_caps_and_resets() {
        let mut b = Backoff::new(5, 30);
        let v: Vec<u64> = (0..5).map(|_| b.next_delay()).collect();
        assert_eq!(v, [5, 10, 20, 30, 30]);
        b.reset();
        assert_eq!(b.next_delay(), 5);
    }

    #[test]
    fn log_lines_are_json_with_event_name() {
        let (log, buf) = test_log(FakeClock::new(100));
        log.event("starting", json!({"version": "0.1.0"}));
        log.warn("hello");
        let lines = events(&buf);
        assert_eq!(lines[0]["event"], "starting");
        assert_eq!(lines[0]["ts"], 100);
        assert_eq!(lines[1]["level"], "warn");
    }

    #[test]
    fn shutdown_wakes_waiters() {
        let s = Shutdown::new();
        assert!(!s.wait(Duration::from_millis(1)));
        s.request();
        assert!(s.wait(Duration::from_secs(5)));
    }
}
