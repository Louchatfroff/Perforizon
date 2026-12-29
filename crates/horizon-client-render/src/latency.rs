use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::graphics::Graphics;

const WINDOW: usize = 240;
const STALE: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Window {
    pending: Option<Instant>,
    millis: VecDeque<f32>,
}

impl Window {
    fn take(&mut self, now: Instant) -> Option<Instant> {
        self.pending
            .take()
            .filter(|at| now.saturating_duration_since(*at) < STALE)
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

static STATE: Mutex<Window> = Mutex::new(Window {
    pending: None,
    millis: VecDeque::new(),
});
static SCREEN: Mutex<Window> = Mutex::new(Window {
    pending: None,
    millis: VecDeque::new(),
});
static TO_SCREEN: AtomicBool = AtomicBool::new(false);
static PACED: AtomicBool = AtomicBool::new(false);

fn lock(window: &'static Mutex<Window>) -> std::sync::MutexGuard<'static, Window> {
    window
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn state() -> std::sync::MutexGuard<'static, Window> {
    lock(&STATE)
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
    lock(&SCREEN).push(input.elapsed().as_secs_f32() * 1000.0);
}

pub fn screen_summary() -> Option<Summary> {
    lock(&SCREEN).summary()
}




pub fn mark_input() {
    state().pending.get_or_insert_with(Instant::now);
}

pub(crate) fn take_input() -> Option<Instant> {
    state().take(Instant::now())
}

pub(crate) fn track(input: Instant, queue: &wgpu::Queue) {
    queue.on_submitted_work_done(move || {
        state().push(input.elapsed().as_secs_f32() * 1000.0);
    });
}

pub fn summary() -> Option<Summary> {
    state().summary()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_keeps_the_latest_samples() {
        let mut window = Window::default();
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
        let mut window = Window {
            pending: Some(at),
            ..Window::default()
        };
        assert_eq!(window.take(at + STALE / 2), Some(at));
        window.pending = Some(at);
        assert_eq!(window.take(at + STALE), None);
        assert_eq!(window.pending, None);
    }
}
