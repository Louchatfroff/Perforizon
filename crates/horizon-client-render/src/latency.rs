use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::graphics::{Graphics, LowLatencyMode};

const WINDOW: usize = 240;
const MODES: usize = 2 * LowLatencyMode::ALL.len();
const STALE: Duration = Duration::from_secs(1);

struct Window {
    millis: VecDeque<f32>,
}

impl Window {
    const fn new() -> Self {
        Self {
            millis: VecDeque::new(),
        }
    }

    fn push(&mut self, ms: f32) {
        if self.millis.len() == WINDOW {
            self.millis.pop_front();
        }
        self.millis.push_back(ms);
    }

    fn summary(&self) -> Option<Summary> {
        let mut sorted: Vec<f32> = self.millis.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let last = sorted.len().checked_sub(1)?;
        Some(Summary {
            average: sorted.iter().sum::<f32>() / sorted.len() as f32,
            worst: sorted[last],
            median: sorted[last / 2],
            p99: sorted[last * 99 / 100],
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub average: f32,
    pub worst: f32,
    pub median: f32,
    pub p99: f32,
}

struct Samples {
    pending: Option<Instant>,
    since: Option<Instant>,
    input: [Window; MODES],
    screen: [Window; MODES],
}

impl Samples {
    const fn new() -> Self {
        Self {
            pending: None,
            since: None,
            input: [const { Window::new() }; MODES],
            screen: [const { Window::new() }; MODES],
        }
    }

    fn take(&mut self, now: Instant) -> Option<Instant> {
        self.pending
            .take()
            .filter(|at| now.saturating_duration_since(*at) < STALE)
    }

    fn counts(&self, input: Instant) -> bool {
        self.since.is_none_or(|since| input >= since)
    }
}

static SAMPLES: Mutex<Samples> = Mutex::new(Samples::new());
static MODE: AtomicUsize = AtomicUsize::new(0);
static TO_SCREEN: AtomicBool = AtomicBool::new(false);
static PACED: AtomicBool = AtomicBool::new(false);

fn samples() -> std::sync::MutexGuard<'static, Samples> {
    SAMPLES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn mode_index(low_latency: LowLatencyMode, warped: bool) -> usize {
    2 * low_latency as usize + usize::from(warped)
}

fn mode() -> usize {
    MODE.load(Ordering::Relaxed)
}

pub(crate) fn set_mode(low_latency: LowLatencyMode, warped: bool) {
    let index = mode_index(low_latency, warped);
    if mode() != index {
        samples().since = Some(Instant::now());
        MODE.store(index, Ordering::Relaxed);
    }
}

pub(crate) fn plan(settings: &Graphics) {
    TO_SCREEN.store(settings.latency_hud, Ordering::Relaxed);
    PACED.store(settings.low_latency.paced().is_some(), Ordering::Relaxed);
}

#[cfg(not(target_vendor = "apple"))]
pub(crate) fn device_extensions(adapter: &wgpu::Adapter) -> Vec<String> {
    horizon_hdr::low_latency::device_extensions(
        adapter,
        TO_SCREEN.load(Ordering::Relaxed),
        PACED.load(Ordering::Relaxed),
    )
}

pub(crate) fn shown(input: Instant) {
    let ms = input.elapsed().as_secs_f32() * 1000.0;
    let mut samples = samples();
    if samples.counts(input) {
        samples.screen[mode()].push(ms);
    }
}

pub fn screen_summary() -> Option<Summary> {
    samples().screen[mode()].summary()
}

pub fn mark_input() {
    samples().pending.get_or_insert_with(Instant::now);
}

pub fn mark_motion() {
    if mode() % 2 == 0 {
        mark_input();
    }
}

pub(crate) fn take_input() -> Option<Instant> {
    samples().take(Instant::now())
}

pub(crate) fn track(input: Instant, queue: &wgpu::Queue) {
    queue.on_submitted_work_done(move || {
        let ms = input.elapsed().as_secs_f32() * 1000.0;
        let mut samples = samples();
        if samples.counts(input) {
            samples.input[mode()].push(ms);
        }
    });
}

pub fn summary() -> Option<Summary> {
    samples().input[mode()].summary()
}



pub struct ModeSummary {
    pub low_latency: LowLatencyMode,
    pub frame_warp: bool,
    pub input: Summary,
    pub screen: Option<Summary>,
}

pub fn comparison() -> Vec<ModeSummary> {
    let samples = samples();
    LowLatencyMode::ALL
        .into_iter()
        .flat_map(|low_latency| [(low_latency, false), (low_latency, true)])
        .filter_map(|(low_latency, frame_warp)| {
            let index = mode_index(low_latency, frame_warp);
            Some(ModeSummary {
                low_latency,
                frame_warp,
                input: samples.input[index].summary()?,
                screen: samples.screen[index].summary(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_keeps_the_latest_samples() {
        let mut window = Window::new();
        assert_eq!(window.summary(), None);
        for i in 0..WINDOW + 10 {
            window.push(i as f32);
        }
        let average = (10..WINDOW + 10).sum::<usize>() as f32 / WINDOW as f32;
        assert_eq!(
            window.summary(),
            Some(Summary {
                average,
                worst: 249.0,
                median: 129.0,
                p99: 246.0,
            })
        );
    }

    #[test]
    fn an_input_left_over_from_unpresented_frames_is_dropped() {
        let at = Instant::now();
        let mut samples = Samples::new();
        samples.pending = Some(at);
        assert_eq!(samples.take(at + STALE / 2), Some(at));
        samples.pending = Some(at);
        assert_eq!(samples.take(at + STALE), None);
        assert_eq!(samples.pending, None);
    }

    #[test]
    fn an_input_read_before_a_change_of_mode_counts_for_no_mode() {
        let at = Instant::now();
        let mut samples = Samples::new();
        assert!(samples.counts(at));
        samples.since = Some(at + STALE);
        assert!(!samples.counts(at));
        assert!(samples.counts(at + STALE));
    }

    #[test]
    fn each_mode_has_its_own_window() {
        let mut seen: Vec<usize> = LowLatencyMode::ALL
            .into_iter()
            .flat_map(|low_latency| [false, true].map(|warped| mode_index(low_latency, warped)))
            .collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..MODES).collect::<Vec<_>>());
    }
}
