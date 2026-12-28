use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

const WINDOW: usize = 240;

#[derive(Default)]
struct Window {
    pending: Option<Instant>,
    millis: VecDeque<f32>,
}

impl Window {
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
    state().pending.take()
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
}
