use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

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

    fn summary(&self) -> Option<(f32, f32)> {
        let samples = self.millis.len();
        (samples > 0).then(|| {
            (
                self.millis.iter().sum::<f32>() / samples as f32,
                self.millis.iter().copied().fold(0.0, f32::max),
            )
        })
    }
}

static STATE: Mutex<Window> = Mutex::new(Window {
    pending: None,
    millis: VecDeque::new(),
});

fn state() -> std::sync::MutexGuard<'static, Window> {
    STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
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

pub fn summary() -> Option<(f32, f32)> {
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
        assert_eq!(window.summary(), Some((average, (WINDOW + 9) as f32)));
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
