use crate::events::{LogLevel, Source};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_LOG_MESSAGE_CHARS: usize = 600;

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

#[derive(Default)]
pub struct ManualClock(AtomicU64);

impl ManualClock {
    pub fn new(start_ms: u64) -> Self {
        ManualClock(AtomicU64::new(start_ms))
    }

    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn set(&self, ms: u64) {
        self.0.store(ms, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogEntry {
    pub ts_ms: u64,
    pub source: Source,
    pub level: LogLevel,
    pub message: String,
}

pub struct ConnectionLog {
    capacity: usize,
    entries: VecDeque<LogEntry>,
    dropped: u64,
}

impl ConnectionLog {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        ConnectionLog {
            capacity,
            entries: VecDeque::with_capacity(capacity.min(1024)),
            dropped: 0,
        }
    }

    pub fn push(&mut self, ts_ms: u64, source: Source, level: LogLevel, message: &str) -> LogEntry {
        let message: String = if message.chars().count() > MAX_LOG_MESSAGE_CHARS {
            let mut cut: String = message.chars().take(MAX_LOG_MESSAGE_CHARS).collect();
            cut.push_str("...");
            cut
        } else {
            message.to_string()
        };
        let entry = LogEntry {
            ts_ms,
            source,
            level,
            message,
        };
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
            self.dropped += 1;
        }
        self.entries.push_back(entry.clone());
        entry
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn tail(&self, n: usize) -> Vec<LogEntry> {
        let skip = self.entries.len().saturating_sub(n);
        self.entries.iter().skip(skip).cloned().collect()
    }

    pub fn since(&self, ts_ms: u64) -> Vec<LogEntry> {
        self.entries
            .iter()
            .filter(|e| e.ts_ms > ts_ms)
            .cloned()
            .collect()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SessionState {
    Off,
    Starting,
    Running { players: u32 },
    Degraded { reason: String },
    Stopped,
}

impl SessionState {
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            SessionState::Starting | SessionState::Running { .. } | SessionState::Degraded { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum CompanionState {
    Idle,
    Preparing,
    Starting,
    Running,
    Backoff { attempt: u32, wait_ms: u64 },
    GaveUp { reason: String },
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Player {
    pub bedrock_name: String,
    pub java_name: String,
    pub xuid: Option<String>,
    pub uuid: Option<String>,
    pub device_os: Option<i32>,
    pub language: Option<String>,
    pub ping_ms: Option<u32>,
    pub joined_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignInPrompt {
    pub url: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub state: SessionState,
    pub geyser: CompanionState,
    pub xbox: CompanionState,
    pub players: u32,
    pub bedrock_port: u16,
    pub xbox_gamertag: Option<String>,
    pub xbox_session_active: bool,
    pub xbox_sign_in: Option<SignInPrompt>,
    pub geyser_version: Option<String>,
    pub xbox_bedrock_version: Option<String>,
    pub restarts: u32,
    pub started_at_ms: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_keeps_the_newest_and_counts_drops() {
        let mut log = ConnectionLog::new(3);
        for i in 0..5u64 {
            log.push(i, Source::Bridge, LogLevel::Info, &format!("m{i}"));
        }
        assert_eq!(log.len(), 3);
        assert_eq!(log.dropped(), 2);
        let msgs: Vec<_> = log.tail(10).into_iter().map(|e| e.message).collect();
        assert_eq!(msgs, ["m2", "m3", "m4"]);
        let last: Vec<_> = log.tail(1).into_iter().map(|e| e.message).collect();
        assert_eq!(last, ["m4"]);
        assert_eq!(log.since(3).len(), 1);
    }

    #[test]
    fn long_messages_are_bounded_and_clear_works() {
        let mut log = ConnectionLog::new(0);
        let e = log.push(1, Source::Geyser, LogLevel::Warn, &"x".repeat(5000));
        assert_eq!(e.message.chars().count(), MAX_LOG_MESSAGE_CHARS + 3);
        assert_eq!(log.len(), 1);
        log.clear();
        assert!(log.is_empty());
    }

    #[test]
    fn manual_clock_is_controlled_by_the_test() {
        let c = ManualClock::new(10);
        c.advance(5);
        assert_eq!(c.now_ms(), 15);
        c.set(1);
        assert_eq!(c.now_ms(), 1);
        assert!(SystemClock.now_ms() > 1_600_000_000_000);
    }

    #[test]
    fn active_states() {
        assert!(!SessionState::Off.is_active());
        assert!(!SessionState::Stopped.is_active());
        assert!(SessionState::Running { players: 0 }.is_active());
        assert!(SessionState::Degraded { reason: "x".into() }.is_active());
    }
}
