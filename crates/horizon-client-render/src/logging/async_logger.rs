// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce
// Translated from Async Logger, https://github.com/decce6/asynclogger
// Commit 6f676268f51d826981c146a0aaf4f236979bd9f8
// Sources: AsyncFilter.java, AsyncLogger.java, AsyncLoggerConfig.java, FilterImpl.java,
// FilteringInfo.java, LoggerConfigurator.java, FilteringPrintStream.java, ConfigLoader.java

use std::collections::VecDeque;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use log::Level;
use regex::Regex;

use super::{Out, RECENT, WRITER_THREAD, Writer, format_lines};

const MOD_DEFAULT_RING_BUFFER_SIZE: usize = 16 * 1024;
const LOG4J_DEFAULT_RING_BUFFER_SIZE: usize = 4 * 1024;
const MINIMUM_RING_BUFFER_SIZE: usize = 128;
const MAXIMUM_RING_BUFFER_SIZE: usize = 1024 * 1024;
const WAIT_TIMEOUT: Duration = Duration::from_millis(10);
const SLEEP_RETRIES: u32 = 200;
const SLEEP_TIME: Duration = Duration::from_nanos(100);
const YIELD_SPIN_TRIES: u32 = 100;
const ENQUEUE_TIMEOUT: Duration = Duration::from_secs(1);
const FULL_QUEUE_POLL: Duration = Duration::from_millis(1);
const FLUSH_TIMEOUT: Duration = Duration::from_secs(10);

const CONFIG_FILE: &str = "asynclogger.toml";
const CONFIG_EXTRA: &str = "asynclogger";

const DEFAULT_CONFIG: &str = r#"# Settings of the asynchronous log. Start the game again to apply a change.

# Number of lines that the queue can hold. 0 = 16384, -1 = 4096.
ringBufferSize = 0

# How the log thread waits for a line: "Timeout", "Block", "Sleep", "Yield" or "BusySpin".
# Empty = "Timeout". "Yield" and "BusySpin" use one CPU core continuously.
waitStrategy = ""

# "true" or "false". When the queue is full, only one thread at a time waits for a free place.
# Empty = "true".
synchronizeEnqueueWhenQueueFull = ""

# What occurs when the queue is full: "Default" waits for a maximum of 1 second,
# then removes the line. "Discard" removes the less important lines immediately.
# Empty = "Default".
asyncQueueFullPolicy = ""

# With "Discard": lines of this level and of the less important levels are removed.
# Empty = "INFO".
discardThreshold = ""

[filtering]
enabled = false

# false: the log thread applies the filters. true: the thread that writes the line applies them.
global = false

# true: the filters also apply to the terminal. The terminal has the ERROR level.
sysout = false

# Levels to remove: "INFO", "WARN", "ERROR".
levels = []

# Names of the loggers to remove.
loggers = []

# Lines that contain one of these texts are removed.
strings = []

# Lines that fully agree with one of these regular expressions are removed.
regexes = []
"#;

const DEFAULT_EXTRA_CONFIG: &str = "\
# This is the first file of additional filters for the asynchronous log.
# The game adds the filters of all the *.toml files in this folder to the filters of the main file.
# The game does not write to this file again.
[filtering]
levels = []
loggers = []
strings = []
regexes = []
";

static ASYNC_LOGGER: OnceLock<AsyncLogger> = OnceLock::new();



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaitStrategy {
    Block,
    Timeout,
    Sleep,
    Yield,
    BusySpin,
}

impl WaitStrategy {
    fn parse(name: &str) -> Self {
        match name.to_ascii_uppercase().as_str() {
            "BLOCK" => Self::Block,
            "SLEEP" => Self::Sleep,
            "YIELD" => Self::Yield,
            "BUSYSPIN" => Self::BusySpin,
            _ => Self::Timeout,
        }
    }

    fn wait_for<T>(self, queue: &Receiver<T>) -> Option<T> {
        let mut tries = 0;
        loop {
            match self {
                Self::Block => return queue.recv().ok(),
                Self::Timeout => match queue.recv_timeout(WAIT_TIMEOUT) {
                    Ok(event) => return Some(event),
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return None,
                },
                Self::Sleep | Self::Yield | Self::BusySpin => match queue.try_recv() {
                    Ok(event) => return Some(event),
                    Err(TryRecvError::Disconnected) => return None,
                    Err(TryRecvError::Empty) => {}
                },
            }
            tries += 1;
            match self {
                Self::Sleep if tries > SLEEP_RETRIES => {
                    tries = SLEEP_RETRIES;
                    std::thread::sleep(SLEEP_TIME);
                }
                Self::Sleep if tries > SLEEP_RETRIES / 2 => std::thread::yield_now(),
                Self::Yield if tries > YIELD_SPIN_TRIES => {
                    tries = YIELD_SPIN_TRIES;
                    std::thread::yield_now();
                }
                _ => {
                    tries = tries.min(SLEEP_RETRIES);
                    std::hint::spin_loop();
                }
            }
        }
    }
}



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EventRoute {
    Enqueue,
    Synchronous,
    Discard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AsyncQueueFullPolicy {
    Default,
    Discard { threshold: Level },
}

impl AsyncQueueFullPolicy {
    fn get_route(self, on_background_thread: bool, level: Level) -> EventRoute {
        match self {
            Self::Discard { threshold } if level >= threshold => EventRoute::Discard,
            _ if on_background_thread => EventRoute::Synchronous,
            _ => EventRoute::Enqueue,
        }
    }
}



struct AsyncLoggerConfig {
    ring_buffer_size: i64,
    wait_strategy: String,
    synchronize_enqueue_when_queue_full: String,
    async_queue_full_policy: String,
    discard_threshold: String,
    filtering: bool,
    filter_global: bool,
    filter_sys_out: bool,
    levels: Vec<String>,
    loggers: Vec<String>,
    strings: Vec<String>,
    regexes: Vec<String>,
}

fn string_list(filtering: Option<&toml::Table>, key: &str) -> Vec<String> {
    let list = filtering.and_then(|table| table.get(key)?.as_array());
    list.into_iter()
        .flatten()
        .filter_map(|value| value.as_str().map(str::to_owned))
        .collect()
}

fn combine_lists(dest: &mut Vec<String>, source: Vec<String>) {
    for value in source {
        if !dest.contains(&value) {
            dest.push(value);
        }
    }
}

impl AsyncLoggerConfig {
    fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let table = toml::from_str::<toml::Table>(text)?;
        let filtering = table.get("filtering").and_then(toml::Value::as_table);
        let text = |key: &str| {
            let value = table.get(key).and_then(toml::Value::as_str);
            value.unwrap_or_default().to_owned()
        };
        let flag = |key: &str| {
            filtering
                .and_then(|table| table.get(key)?.as_bool())
                .unwrap_or(false)
        };
        Ok(Self {
            ring_buffer_size: table
                .get("ringBufferSize")
                .and_then(toml::Value::as_integer)
                .unwrap_or(0),
            wait_strategy: text("waitStrategy"),
            synchronize_enqueue_when_queue_full: text("synchronizeEnqueueWhenQueueFull"),
            async_queue_full_policy: text("asyncQueueFullPolicy"),
            discard_threshold: text("discardThreshold"),
            filtering: flag("enabled"),
            filter_global: flag("global"),
            filter_sys_out: flag("sysout"),
            levels: string_list(filtering, "levels"),
            loggers: string_list(filtering, "loggers"),
            strings: string_list(filtering, "strings"),
            regexes: string_list(filtering, "regexes"),
        })
    }

    fn load(config_path: &Path, errors: &mut Vec<String>) -> Self {
        let file = config_path.join(CONFIG_FILE);
        let extra_path = config_path.join(CONFIG_EXTRA);
        if !extra_path.exists() {
            let _ = fs::create_dir_all(&extra_path);
            let _ = fs::write(extra_path.join("default.toml"), DEFAULT_EXTRA_CONFIG);
        }
        if !file.exists() {
            let _ = fs::write(&file, DEFAULT_CONFIG);
        }
        let mut config = read_config(&file, errors)
            .or_else(|| Self::parse(DEFAULT_CONFIG).ok())
            .expect("the default configuration is valid");
        config.load_extras(&extra_path, errors);
        config
    }

    fn load_extras(&mut self, path: &Path, errors: &mut Vec<String>) {
        let mut entries: Vec<_> = match fs::read_dir(path) {
            Ok(entries) => entries.flatten().collect(),
            Err(error) => {
                errors.push(format!("Failed to load extra filters! {error}"));
                return;
            }
        };
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                self.load_extras(&path, errors);
            } else if kind.is_file()
                && path.extension().is_some_and(|extension| extension == "toml")
                && let Some(extra) = read_config(&path, errors)
            {
                combine_lists(&mut self.levels, extra.levels);
                combine_lists(&mut self.loggers, extra.loggers);
                combine_lists(&mut self.strings, extra.strings);
                combine_lists(&mut self.regexes, extra.regexes);
            }
        }
    }

    fn ring_buffer_size(&self) -> usize {
        match self.ring_buffer_size {
            0 => MOD_DEFAULT_RING_BUFFER_SIZE,
            size if size < 0 => LOG4J_DEFAULT_RING_BUFFER_SIZE,
            size => usize::try_from(size)
                .unwrap_or(MAXIMUM_RING_BUFFER_SIZE)
                .clamp(MINIMUM_RING_BUFFER_SIZE, MAXIMUM_RING_BUFFER_SIZE)
                .next_power_of_two(),
        }
    }

    fn queue_full_policy(&self) -> AsyncQueueFullPolicy {
        if self.async_queue_full_policy.eq_ignore_ascii_case("Discard") {
            AsyncQueueFullPolicy::Discard {
                threshold: self.discard_threshold.parse().unwrap_or(Level::Info),
            }
        } else {
            AsyncQueueFullPolicy::Default
        }
    }
}

fn read_config(file: &Path, errors: &mut Vec<String>) -> Option<AsyncLoggerConfig> {
    let config = fs::read_to_string(file)
        .map_err(|error| error.to_string())
        .and_then(|text| AsyncLoggerConfig::parse(&text).map_err(|error| error.to_string()));
    config
        .map_err(|error| {
            errors.push(format!(
                "Failed to read configuration {}! {error}",
                file.display()
            ));
        })
        .ok()
}



#[derive(Default)]
struct FilterImpl {
    levels: Vec<Level>,
    loggers: Vec<String>,
    strings: Vec<String>,
    regexes: Vec<Regex>,
}

impl FilterImpl {
    fn compile_filters(config: &AsyncLoggerConfig, errors: &mut Vec<String>) -> Self {
        let mut filter = Self {
            loggers: config.loggers.clone(),
            strings: config.strings.clone(),
            ..Self::default()
        };
        for level in &config.levels {
            match level.parse() {
                Ok(level) => filter.levels.push(level),
                Err(_) => errors.push(format!("Invalid level {level}, ignoring")),
            }
        }
        for regex in &config.regexes {
            let whole = Regex::new(regex).and_then(|_| Regex::new(&format!(r"\A(?:{regex})\z")));
            match whole {
                Ok(regex) => filter.regexes.push(regex),
                Err(error) => errors.push(format!("Invalid regex {regex}, ignoring: {error}")),
            }
        }
        filter
    }

    fn check_level(&self, level: Level) -> bool {
        self.levels.contains(&level)
    }

    fn check_logger(&self, logger_name: &str) -> bool {
        self.loggers.iter().any(|logger| logger == logger_name)
    }

    fn check_strings(&self, message: &str) -> bool {
        self.strings
            .iter()
            .any(|string| message.contains(string.as_str()))
    }

    fn check_regexes(&self, message: &str) -> bool {
        self.regexes.iter().any(|regex| regex.is_match(message))
    }

    fn check_message(&self, message: &str) -> bool {
        self.check_strings(message) || self.check_regexes(message)
    }

    fn filter(&self, logger_name: &str, level: Level, message: &str) -> bool {
        self.check_level(level) || self.check_logger(logger_name) || self.check_message(message)
    }
}

#[derive(Default)]
struct AsyncFilter {
    global: Option<FilterImpl>,
    logger_config: Option<FilterImpl>,
    sys_out: bool,
}

impl AsyncFilter {
    fn filter(&self, event: &LogEvent) -> bool {
        self.logger_config.as_ref().is_some_and(|filter| {
            filter.filter(
                &event.logger_name,
                event.level,
                &event.message[event.prefix..],
            )
        })
    }

    fn filter_print(&self, message: &str) -> bool {
        self.sys_out
            && self
                .global
                .as_ref()
                .or(self.logger_config.as_ref())
                .is_some_and(|filter| {
                    filter.check_level(Level::Error) || filter.check_message(message)
                })
    }
}



pub(super) struct LogEvent {
    pub(super) time: DateTime<Local>,
    pub(super) thread: String,
    pub(super) level: Level,
    pub(super) logger_name: String,
    pub(super) message: String,
    pub(super) prefix: usize,
    pub(super) stderr: bool,
}

impl LogEvent {
    fn lines(&self) -> Vec<String> {
        format_lines(&self.time, &self.thread, self.level, &self.message)
    }
}

enum Queued {
    Event(Arc<LogEvent>),
    Flush(SyncSender<()>),
}

fn run(
    mut writer: Writer,
    queue: &Receiver<Queued>,
    wait_strategy: WaitStrategy,
    filter: &AsyncFilter,
) {
    while let Some(queued) = wait_strategy.wait_for(queue) {
        match queued {
            Queued::Event(event) if filter.filter(&event) => {}
            Queued::Event(event) => writer.write(Out::Write {
                date: event.time.date_naive(),
                lines: event.lines(),
                stderr: (event.stderr && !filter.filter_print(&event.message))
                    .then(|| event.message.clone()),
            }),
            Queued::Flush(done) => writer.write(Out::Flush(done)),
        }
    }
}



pub(super) struct AsyncLogger {
    queue: SyncSender<Queued>,
    queue_full_enqueue_lock: Option<Mutex<()>>,
    queue_full_policy: AsyncQueueFullPolicy,
    discard_count: AtomicU64,
    stalled: AtomicBool,
    filter: Arc<AsyncFilter>,
    recent: Mutex<VecDeque<Arc<LogEvent>>>,
}

pub(super) fn get() -> Option<&'static AsyncLogger> {
    ASYNC_LOGGER.get()
}

fn on_background_thread() -> bool {
    std::thread::current().name() == Some(WRITER_THREAD)
}

pub(super) struct Configured {
    pub(super) message: String,
    pub(super) errors: Vec<String>,
}

pub(super) fn configure(writer: Writer, config_path: &Path) -> io::Result<Configured> {
    let mut errors = Vec::new();
    let config = AsyncLoggerConfig::load(config_path, &mut errors);
    let mut filter = AsyncFilter::default();
    if config.filtering {
        let compiled = Some(FilterImpl::compile_filters(&config, &mut errors));
        if config.filter_global {
            filter.global = compiled;
        } else {
            filter.logger_config = compiled;
        }
        filter.sys_out = config.filter_sys_out;
    }
    let filter = Arc::new(filter);
    let (queue, events) = mpsc::sync_channel(config.ring_buffer_size());
    let wait_strategy = WaitStrategy::parse(&config.wait_strategy);
    let writer_filter = filter.clone();
    std::thread::Builder::new()
        .name(WRITER_THREAD.into())
        .spawn(move || run(writer, &events, wait_strategy, &writer_filter))?;
    let synchronize = !config
        .synchronize_enqueue_when_queue_full
        .eq_ignore_ascii_case("false");
    let _ = ASYNC_LOGGER.set(AsyncLogger {
        queue,
        queue_full_enqueue_lock: synchronize.then(Mutex::default),
        queue_full_policy: config.queue_full_policy(),
        discard_count: AtomicU64::new(0),
        stalled: AtomicBool::new(false),
        filter,
        recent: Mutex::default(),
    });
    Ok(Configured {
        message: format!(
            "Successfully configured async logger context with [filtering.enabled={}, filtering.global={}]",
            config.filtering, config.filter_global
        ),
        errors,
    })
}

impl AsyncLogger {
    pub(super) fn filter_before_event(
        &self,
        logger_name: &str,
        level: Level,
        message: fmt::Arguments,
    ) -> bool {
        self.filter.global.as_ref().is_some_and(|filter| {
            filter.check_level(level)
                || filter.check_logger(logger_name)
                || match message.as_str() {
                    Some(message) => filter.check_message(message),
                    None => filter.check_message(&message.to_string()),
                }
        })
    }

    pub(super) fn log(&self, event: LogEvent) {
        let level = event.level;
        let event = Arc::new(event);
        {
            let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
            if recent.len() == RECENT {
                recent.pop_front();
            }
            recent.push_back(event.clone());
        }
        let queued = match self.queue.try_send(Queued::Event(event)) {
            Ok(()) => return self.stalled.store(false, Ordering::Relaxed),
            Err(TrySendError::Full(queued)) => queued,
            Err(TrySendError::Disconnected(queued)) => return print_synchronously(&queued),
        };
        match self
            .queue_full_policy
            .get_route(on_background_thread(), level)
        {
            EventRoute::Discard => {
                self.discard_count.fetch_add(1, Ordering::Relaxed);
            }
            EventRoute::Synchronous => print_synchronously(&queued),
            EventRoute::Enqueue => {
                let _one_at_a_time = self
                    .queue_full_enqueue_lock
                    .as_ref()
                    .map(|lock| lock.lock().unwrap_or_else(PoisonError::into_inner));
                let timeout = if self.stalled.load(Ordering::Relaxed) {
                    Duration::ZERO
                } else {
                    ENQUEUE_TIMEOUT
                };
                match self.send_before(queued, Instant::now() + timeout) {
                    Ok(()) => self.stalled.store(false, Ordering::Relaxed),
                    Err(TrySendError::Full(_)) => {
                        self.stalled.store(true, Ordering::Relaxed);
                        self.discard_count.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(TrySendError::Disconnected(queued)) => print_synchronously(&queued),
                }
            }
        }
    }

    fn send_before(
        &self,
        mut queued: Queued,
        deadline: Instant,
    ) -> Result<(), TrySendError<Queued>> {
        loop {
            queued = match self.queue.try_send(queued) {
                Err(TrySendError::Full(queued)) if Instant::now() < deadline => queued,
                sent => return sent,
            };
            std::thread::sleep(FULL_QUEUE_POLL);
        }
    }

    pub(super) fn flush(&self) {
        if on_background_thread() {
            return;
        }
        let discarded = self.discard_count.swap(0, Ordering::Relaxed);
        if discarded > 0 {
            log::warn!("The full log queue discarded {discarded} lines");
        }
        let (done, wait) = mpsc::sync_channel(1);
        let deadline = Instant::now() + FLUSH_TIMEOUT;
        if self.send_before(Queued::Flush(done), deadline).is_ok() {
            let _ = wait.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        }
    }

    pub(super) fn recent_lines(&self) -> Vec<String> {
        let recent = self
            .recent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut lines: Vec<String> = recent
            .iter()
            .filter(|event| !self.filter.filter(event))
            .flat_map(|event| event.lines())
            .collect();
        lines.drain(..lines.len().saturating_sub(RECENT));
        lines
    }
}

fn print_synchronously(queued: &Queued) {
    if let Queued::Event(event) = queued
        && event.stderr
    {
        eprintln!("{}", event.message);
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    fn filter(text: &str) -> (FilterImpl, Vec<String>) {
        let mut errors = Vec::new();
        let config = AsyncLoggerConfig::parse(text).unwrap();
        (
            FilterImpl::compile_filters(&config, &mut errors),
            errors,
        )
    }

    #[test]
    fn the_default_files_are_valid_and_filter_nothing() {
        for text in [DEFAULT_CONFIG, DEFAULT_EXTRA_CONFIG] {
            let (filter, errors) = filter(text);
            assert!(errors.is_empty() && !filter.filter("a", Level::Error, "b"));
        }
        let config = AsyncLoggerConfig::parse(DEFAULT_CONFIG).unwrap();
        assert_eq!(config.ring_buffer_size(), MOD_DEFAULT_RING_BUFFER_SIZE);
    }

    #[test]
    fn each_filter_removes_its_lines_only() {
        let (filter, errors) = filter(
            r#"
            [filtering]
            levels = ["WARN", "loud"]
            loggers = ["wgpu_core"]
            strings = ["noise"]
            regexes = ["Saved \\d+ chunks", "("]
            "#,
        );
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(filter.filter("a", Level::Warn, "x"));
        assert!(filter.filter("wgpu_core", Level::Info, "x"));
        assert!(!filter.filter("wgpu_core::device", Level::Info, "x"));
        assert!(filter.filter("a", Level::Info, "some noise here"));
        assert!(filter.filter("a", Level::Info, "Saved 12 chunks"));
        assert!(!filter.filter("a", Level::Info, "Saved 12 chunks now"));
    }

    #[test]
    fn a_full_queue_discards_only_less_important_lines() {
        let discard = AsyncQueueFullPolicy::Discard {
            threshold: Level::Info,
        };
        assert_eq!(discard.get_route(false, Level::Info), EventRoute::Discard);
        assert_eq!(discard.get_route(false, Level::Warn), EventRoute::Enqueue);
        let default = AsyncQueueFullPolicy::Default;
        assert_eq!(default.get_route(false, Level::Info), EventRoute::Enqueue);
        assert_eq!(
            default.get_route(true, Level::Info),
            EventRoute::Synchronous
        );
    }

    #[test]
    fn a_blocked_writer_stops_the_caller_once_and_not_for_ever() {
        let (queue, _blocked) = mpsc::sync_channel(1);
        let logger = AsyncLogger {
            queue,
            queue_full_enqueue_lock: Some(Mutex::default()),
            queue_full_policy: AsyncQueueFullPolicy::Default,
            discard_count: AtomicU64::new(0),
            stalled: AtomicBool::new(false),
            filter: Arc::default(),
            recent: Mutex::default(),
        };
        let began = Instant::now();
        for _ in 0..50 {
            logger.log(LogEvent {
                time: Local::now(),
                thread: String::new(),
                level: Level::Info,
                logger_name: String::new(),
                message: String::new(),
                prefix: 0,
                stderr: false,
            });
        }
        let waited = began.elapsed();
        assert!(waited >= ENQUEUE_TIMEOUT && waited < 5 * ENQUEUE_TIMEOUT, "{waited:?}");
        assert_eq!(logger.discard_count.load(Ordering::Relaxed), 49);
        let flush = Queued::Flush(mpsc::sync_channel(1).0);
        let full = logger.send_before(flush, Instant::now());
        assert!(matches!(full, Err(TrySendError::Full(_))));
    }

    #[test]
    fn every_wait_strategy_drains_the_queue_and_ends_with_it() {
        for name in ["", "Block", "Timeout", "Sleep", "Yield", "BusySpin"] {
            let strategy = WaitStrategy::parse(name);
            let (send, receive) = mpsc::sync_channel(4);
            let sender = std::thread::spawn(move || {
                for i in 0..100 {
                    send.send(i).unwrap();
                }
            });
            let got: Vec<i32> = std::iter::from_fn(|| strategy.wait_for(&receive)).collect();
            sender.join().unwrap();
            assert_eq!(got, (0..100).collect::<Vec<_>>(), "{name}");
        }
    }
}
