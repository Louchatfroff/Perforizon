//! What the game asks of the loop that runs it.
//!
//! A window's game runs inside winit's event loop, and its methods used to take winit's
//! `ActiveEventLoop` only to stop the loop or to say when to wake next. A headless client
//! (#4951) has no display, so it cannot have that loop: it runs its own, and hands the same
//! methods this trait instead. winit's loop implements it, so a window's game is unchanged.

use std::cell::Cell;
use std::time::{Duration, Instant};

use horizon_client::event_thread::{self, LoopEvent};
use horizon_client::graphics::Graphics;
use winit::application::ApplicationHandler;
use winit::error::EventLoopError;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::{CustomCursor, CustomCursorSource, Window, WindowAttributes, WindowId};

/// A successful frame only permits polling until the next idle iteration. If
/// the compositor stops delivering redraws, the old result must not keep the
/// loop spinning indefinitely. Offscreen frames are driven by the loop itself.
pub(super) fn redraw_flow(frame_drawn: &mut bool, offscreen: bool, now: Instant) -> ControlFlow {
    let drew_frame = std::mem::take(frame_drawn);
    if offscreen || drew_frame {
        ControlFlow::Poll
    } else {
        ControlFlow::WaitUntil(now + Duration::from_millis(16))
    }
}

pub(crate) trait EventLoopCtl {
    /// Ends the loop after the current iteration (`ActiveEventLoop::exit`).
    fn exit(&self);
    /// When the loop wakes next (`ActiveEventLoop::set_control_flow`).
    fn set_control_flow(&self, flow: ControlFlow);

    fn create_window(&self, _: WindowAttributes) -> horizon_client::Result<Window> {
        Err("this event loop opens no window".into())
    }

    fn create_custom_cursor(&self, _: CustomCursorSource) -> Option<CustomCursor> {
        None
    }

    fn disallow_window_tabbing(&self) {}
}

impl EventLoopCtl for ActiveEventLoop {
    fn exit(&self) {
        ActiveEventLoop::exit(self);
    }
    fn set_control_flow(&self, flow: ControlFlow) {
        ActiveEventLoop::set_control_flow(self, flow);
    }
    fn create_window(&self, attributes: WindowAttributes) -> horizon_client::Result<Window> {
        Ok(ActiveEventLoop::create_window(self, attributes)?)
    }
    fn create_custom_cursor(&self, source: CustomCursorSource) -> Option<CustomCursor> {
        Some(ActiveEventLoop::create_custom_cursor(self, source))
    }
    #[cfg(target_os = "macos")]
    fn disallow_window_tabbing(&self) {
        use winit::platform::macos::ActiveEventLoopExtMacOS;
        self.set_allows_automatic_window_tabbing(false);
    }
}



pub(crate) trait LoopApp {
    fn resumed(&mut self, event_loop: &dyn EventLoopCtl);

    fn suspended(&mut self, _event_loop: &dyn EventLoopCtl) {}

    fn window_event(&mut self, event_loop: &dyn EventLoopCtl, id: WindowId, event: WindowEvent);

    fn device_event(&mut self, _: &dyn EventLoopCtl, _: DeviceId, _: DeviceEvent) {}

    fn about_to_wait(&mut self, event_loop: &dyn EventLoopCtl);

    fn exiting(&mut self, _event_loop: &dyn EventLoopCtl) {}
}

struct WindowThreadApp<'a, A: ?Sized>(&'a mut A);

impl<A: LoopApp + ?Sized> ApplicationHandler for WindowThreadApp<'_, A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.0.resumed(event_loop);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.0.suspended(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.0.window_event(event_loop, id, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.0.device_event(event_loop, id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_thread::poll_raw_input_handler();
        self.0.about_to_wait(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.0.exiting(event_loop);
    }
}



struct RenderThreadLoop {
    exit: Cell<bool>,
    flow: Cell<ControlFlow>,
}

impl EventLoopCtl for RenderThreadLoop {
    fn exit(&self) {
        self.exit.set(true);
    }

    fn set_control_flow(&self, flow: ControlFlow) {
        self.flow.set(flow);
    }

    fn create_window(&self, attributes: WindowAttributes) -> horizon_client::Result<Window> {
        event_thread::query(move |event_loop| {
            event_loop
                .create_window(attributes)
                .map_err(|error| error.to_string())
        })
        .map_err(Into::into)
    }

    fn create_custom_cursor(&self, source: CustomCursorSource) -> Option<CustomCursor> {
        Some(event_thread::query(move |event_loop| {
            event_loop.create_custom_cursor(source)
        }))
    }
}

fn run_on_render_thread<A: LoopApp + ?Sized>(app: &mut A) -> Result<(), EventLoopError> {
    let event_loop = RenderThreadLoop {
        exit: Cell::new(false),
        flow: Cell::new(ControlFlow::Wait),
    };
    let mut window_system_ended = false;
    let mut redraws = Vec::new();
    while !event_loop.exit.get() {
        event_thread::wait(event_loop.flow.get());
        while let Some(event) = event_thread::next_event() {
            match event {
                LoopEvent::Resumed => app.resumed(&event_loop),
                LoopEvent::Window(id, event) => app.window_event(&event_loop, id, event),
                LoopEvent::Device(id, event) => app.device_event(&event_loop, id, event),
                LoopEvent::Exiting => {
                    window_system_ended = true;
                    event_loop.exit();
                }
            }
            if event_loop.exit.get() {
                break;
            }
        }
        event_thread::take_redraws(&mut redraws);
        for &id in &redraws {
            if !event_loop.exit.get() {
                app.window_event(&event_loop, id, WindowEvent::RedrawRequested);
            }
        }
        if !event_loop.exit.get() {
            app.about_to_wait(&event_loop);
        }
    }
    app.exiting(&event_loop);
    if window_system_ended {
        Err(EventLoopError::ExitFailure(1))
    } else {
        Ok(())
    }
}

pub(super) fn run_app<A: LoopApp + ?Sized>(
    horizon: &Graphics,
    app: &mut A,
) -> Result<(), EventLoopError> {
    let (buffered, handler) = (horizon.buffered_raw_input, horizon.raw_input_handler);
    if event_thread::active() {
        event_thread::open(move || super::loading_screen::game_loop(buffered, handler));
        return run_on_render_thread(app);
    }
    super::loading_screen::game_loop(buffered, handler)?.run_app(&mut WindowThreadApp(app))
}

#[cfg(test)]
pub(super) struct NoEventLoop;

#[cfg(test)]
impl EventLoopCtl for NoEventLoop {
    fn exit(&self) {}
    fn set_control_flow(&self, _: ControlFlow) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_redraw_waits_and_a_new_frame_resumes_polling() {
        let now = Instant::now();
        let mut frame_drawn = true;
        assert_eq!(redraw_flow(&mut frame_drawn, false, now), ControlFlow::Poll);
        assert_eq!(
            redraw_flow(&mut frame_drawn, false, now),
            ControlFlow::WaitUntil(now + Duration::from_millis(16))
        );
        frame_drawn = true;
        assert_eq!(redraw_flow(&mut frame_drawn, false, now), ControlFlow::Poll);
    }

    #[test]
    fn offscreen_keeps_polling_without_a_presented_frame() {
        let mut frame_drawn = false;
        assert_eq!(
            redraw_flow(&mut frame_drawn, true, Instant::now()),
            ControlFlow::Poll
        );
    }
}
