// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce
// Translated from Ixeris, https://github.com/decce6/Ixeris
// Commit e8a9ebee34ec5c9c420e070e888b5d500d744833
// Sources: MainThreadDispatcher.java, RenderThreadDispatcher.java, RenderThreadStarter.java,
// MainMixin.java, MouseHandlerMixin.java, GlfwWindowCache.java, GlfwGlobalCache.java,
// WindowMinimizedStateWorkaround.java, IxerisConfig.java

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::error::EventLoopError;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

pub const SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

const MAIN_THREAD_SLEEP_TIME: Duration = Duration::from_millis(4);

type MainThreadRunnable = Box<dyn FnOnce(&ActiveEventLoop) + Send>;
type LoopBuilder = Box<dyn FnOnce() -> Result<EventLoop<()>, EventLoopError> + Send>;

static EVENT_THREAD: OnceLock<EventThread> = OnceLock::new();



pub enum LoopEvent {
    Resumed,
    Window(WindowId, WindowEvent),
    Device(DeviceId, DeviceEvent),
    Exiting,
}

#[derive(Default)]
struct RenderThreadQueue {
    events: VecDeque<LoopEvent>,
    redraws: Vec<WindowId>,
    held_cursor_move: Option<LoopEvent>,
}

#[derive(Clone, Copy)]
struct WindowCache {
    id: WindowId,
    size: Option<PhysicalSize<u32>>,
    focused: Option<bool>,
}

struct EventThread {
    thread: ThreadId,
    opener: Mutex<Option<Sender<LoopBuilder>>>,
    proxy: OnceLock<Mutex<EventLoopProxy<()>>>,
    main_thread_queue: Mutex<Option<VecDeque<MainThreadRunnable>>>,
    render_thread_queue: Mutex<RenderThreadQueue>,
    render_thread_wake: Condvar,
    suppress_cursor_pos_callbacks: AtomicU32,
    should_exit: AtomicBool,
    windows: Mutex<Vec<WindowCache>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}



impl EventThread {
    fn new(opener: Sender<LoopBuilder>) -> Self {
        Self {
            thread: std::thread::current().id(),
            opener: Mutex::new(Some(opener)),
            proxy: OnceLock::new(),
            main_thread_queue: Mutex::new(Some(VecDeque::new())),
            render_thread_queue: Mutex::default(),
            render_thread_wake: Condvar::new(),
            suppress_cursor_pos_callbacks: AtomicU32::new(0),
            should_exit: AtomicBool::new(false),
            windows: Mutex::default(),
        }
    }

    fn wake_main_thread(&self) {
        if let Some(proxy) = self.proxy.get() {
            let _ = lock(proxy).send_event(());
        }
    }

    fn run_later_on_main_thread(&self, runnable: MainThreadRunnable) {
        if let Some(queue) = &mut *lock(&self.main_thread_queue) {
            queue.push_back(runnable);
        }
        self.wake_main_thread();
    }

    fn replay_main_thread_queue(&self, event_loop: &ActiveEventLoop) {
        loop {
            let next = lock(&self.main_thread_queue)
                .as_mut()
                .and_then(VecDeque::pop_front);
            let Some(runnable) = next else { return };
            runnable(event_loop);
        }
    }

    fn run_later_on_render_thread(&self, event: LoopEvent) {
        let mut queue = lock(&self.render_thread_queue);
        if let LoopEvent::Device(_, DeviceEvent::MouseMotion { delta: (dx, dy) }) = &event
            && let Some(LoopEvent::Device(_, DeviceEvent::MouseMotion { delta: (x, y) })) =
                queue.events.back_mut()
        {
            *x += dx;
            *y += dy;
        } else {
            queue.events.push_back(event);
        }
        drop(queue);
        self.render_thread_wake.notify_one();
    }

    fn redraw(&self, id: WindowId) {
        let mut queue = lock(&self.render_thread_queue);
        if !queue.redraws.contains(&id) {
            queue.redraws.push(id);
        }
        drop(queue);
        self.render_thread_wake.notify_one();
    }

    fn update_cache(&self, id: WindowId, event: &WindowEvent) {
        if !matches!(
            event,
            WindowEvent::Resized(_) | WindowEvent::Focused(_) | WindowEvent::Destroyed
        ) {
            return;
        }
        let mut windows = lock(&self.windows);
        if matches!(event, WindowEvent::Destroyed) {
            windows.retain(|cache| cache.id != id);
            return;
        }
        let at = windows
            .iter()
            .position(|cache| cache.id == id)
            .unwrap_or_else(|| {
                windows.push(WindowCache {
                    id,
                    size: None,
                    focused: None,
                });
                windows.len() - 1
            });
        match event {
            WindowEvent::Resized(size) => windows[at].size = Some(*size),
            WindowEvent::Focused(focused) => windows[at].focused = Some(*focused),
            _ => {}
        }
    }

    fn cached<T>(&self, window: &Window, value: impl Fn(&WindowCache) -> Option<T>) -> Option<T> {
        let id = window.id();
        lock(&self.windows)
            .iter()
            .find(|cache| cache.id == id)
            .and_then(value)
    }
}



struct EventForwarder(&'static EventThread);

impl ApplicationHandler for EventForwarder {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
        self.0.run_later_on_render_thread(LoopEvent::Resumed);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        self.0.replay_main_thread_queue(event_loop);
        if self.0.should_exit.load(Ordering::Acquire) {
            event_loop.exit();
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.0.update_cache(id, &event);
        match event {
            WindowEvent::RedrawRequested => self.0.redraw(id),
            WindowEvent::CursorMoved { .. }
                if self.0.suppress_cursor_pos_callbacks.load(Ordering::Acquire) > 0 =>
            {
                lock(&self.0.render_thread_queue).held_cursor_move =
                    Some(LoopEvent::Window(id, event));
            }
            event => self
                .0
                .run_later_on_render_thread(LoopEvent::Window(id, event)),
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        if matches!(event, DeviceEvent::MouseMotion { .. }) {
            self.0
                .run_later_on_render_thread(LoopEvent::Device(id, event));
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        poll_raw_input_handler();
        #[cfg(windows)]
        if let Some(delta) = horizon_threads::raw_mouse::take() {
            self.0.run_later_on_render_thread(LoopEvent::Device(
                DeviceId::dummy(),
                DeviceEvent::MouseMotion { delta },
            ));
        }
        self.0.replay_main_thread_queue(event_loop);
        if self.0.should_exit.load(Ordering::Acquire) {
            event_loop.exit();
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        if !self.0.should_exit.load(Ordering::Acquire) {
            self.0.run_later_on_render_thread(LoopEvent::Exiting);
        }
        while !self.0.should_exit.load(Ordering::Acquire) {
            self.0.replay_main_thread_queue(event_loop);
            std::thread::sleep(MAIN_THREAD_SLEEP_TIME);
        }
        self.0.replay_main_thread_queue(event_loop);
    }
}

struct CloseMainThreadQueue(&'static EventThread);

impl Drop for CloseMainThreadQueue {
    fn drop(&mut self) {
        lock(&self.0.main_thread_queue).take();
    }
}

fn poll_events(event_thread: &'static EventThread, build: LoopBuilder) {
    let _close = CloseMainThreadQueue(event_thread);
    let event_loop = match build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            log::error!("Horizon: the window system did not start: {error}");
            event_thread.run_later_on_render_thread(LoopEvent::Exiting);
            return;
        }
    };
    let _ = event_thread
        .proxy
        .set(Mutex::new(event_loop.create_proxy()));
    if let Err(error) = event_loop.run_app(&mut EventForwarder(event_thread)) {
        log::warn!("Horizon: the window system stopped: {error}");
    }
}



pub struct RenderThread(&'static EventThread);

impl Drop for RenderThread {
    fn drop(&mut self) {
        lock(&self.0.opener).take();
        self.0.should_exit.store(true, Ordering::Release);
        self.0.wake_main_thread();
    }
}

pub fn run(
    start_render_thread: impl FnOnce(RenderThread) -> io::Result<JoinHandle<()>>,
) -> io::Result<()> {
    let (opener, opened) = mpsc::channel();
    let event_thread = EVENT_THREAD.get_or_init(|| EventThread::new(opener));
    let render_thread = start_render_thread(RenderThread(event_thread))?;
    horizon_threads::raise_event_polling_thread();
    if let Ok(build) = opened.recv() {
        poll_events(event_thread, build);
    }
    if let Err(panic) = render_thread.join() {
        std::panic::resume_unwind(panic);
    }
    Ok(())
}



pub fn is_on_thread() -> bool {
    EVENT_THREAD
        .get()
        .is_none_or(|event_thread| event_thread.thread == std::thread::current().id())
}

pub fn active() -> bool {
    EVENT_THREAD.get().is_some()
}

pub fn open(build: impl FnOnce() -> Result<EventLoop<()>, EventLoopError> + Send + 'static) {
    if let Some(event_thread) = EVENT_THREAD.get()
        && let Some(opener) = lock(&event_thread.opener).take()
    {
        let _ = opener.send(Box::new(build));
    }
}

pub fn query<R: Send + 'static>(
    supplier: impl FnOnce(&ActiveEventLoop) -> R + Send + 'static,
) -> R {
    let event_thread = EVENT_THREAD.get().expect("the event thread runs");
    let (done, result) = mpsc::sync_channel(1);
    event_thread.run_later_on_main_thread(Box::new(move |event_loop| {
        let _ = done.send(supplier(event_loop));
    }));
    result.recv().expect("the window thread has ended")
}

pub fn on_main_thread<R: Send + 'static>(task: impl FnOnce() -> R + Send + 'static) -> R {
    if is_on_thread() {
        task()
    } else {
        query(move |_| task())
    }
}



pub fn next_event() -> Option<LoopEvent> {
    lock(&EVENT_THREAD.get()?.render_thread_queue)
        .events
        .pop_front()
}

pub fn take_redraws(redraws: &mut Vec<WindowId>) {
    redraws.clear();
    if let Some(event_thread) = EVENT_THREAD.get() {
        std::mem::swap(redraws, &mut lock(&event_thread.render_thread_queue).redraws);
    }
}

pub fn wait(flow: ControlFlow) {
    let until = match flow {
        ControlFlow::Poll => return,
        ControlFlow::Wait => None,
        ControlFlow::WaitUntil(until) => Some(until),
    };
    let Some(event_thread) = EVENT_THREAD.get() else {
        return;
    };
    let mut queue = lock(&event_thread.render_thread_queue);
    while queue.events.is_empty() && queue.redraws.is_empty() {
        queue = match until {
            None => event_thread
                .render_thread_wake
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner),
            Some(until) => {
                let left = until.saturating_duration_since(Instant::now());
                if left <= MAIN_THREAD_SLEEP_TIME {
                    drop(queue);
                    horizon_threads::sleep_high_res(left);
                    return;
                }
                event_thread
                    .render_thread_wake
                    .wait_timeout(queue, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
        };
    }
}

pub fn request_redraw(window: &Window) {
    match EVENT_THREAD.get() {
        Some(event_thread) => event_thread.redraw(window.id()),
        None => window.request_redraw(),
    }
}



pub struct SuppressedCursorPosCallbacks(&'static EventThread);

pub fn suppress_cursor_pos_callbacks() -> Option<SuppressedCursorPosCallbacks> {
    let event_thread = EVENT_THREAD.get()?;
    event_thread
        .suppress_cursor_pos_callbacks
        .fetch_add(1, Ordering::AcqRel);
    Some(SuppressedCursorPosCallbacks(event_thread))
}

fn clear_queued_cursor_pos_callbacks(event_thread: &EventThread) {
    lock(&event_thread.render_thread_queue)
        .events
        .retain(|event| {
            !matches!(
                event,
                LoopEvent::Window(_, WindowEvent::CursorMoved { .. }) | LoopEvent::Device(..)
            )
        });
}

impl Drop for SuppressedCursorPosCallbacks {
    fn drop(&mut self) {
        let event_thread = self.0;
        clear_queued_cursor_pos_callbacks(event_thread);
        event_thread.run_later_on_main_thread(Box::new(move |_| {
            let before = event_thread
                .suppress_cursor_pos_callbacks
                .fetch_sub(1, Ordering::AcqRel);
            if before == 1 {
                let held = lock(&event_thread.render_thread_queue)
                    .held_cursor_move
                    .take();
                if let Some(event) = held {
                    event_thread.run_later_on_render_thread(event);
                }
            }
        }));
    }
}



pub fn inner_size(window: &Window) -> PhysicalSize<u32> {
    EVENT_THREAD
        .get()
        .and_then(|event_thread| event_thread.cached(window, |cache| cache.size))
        .unwrap_or_else(|| window.inner_size())
}

pub fn has_focus(window: &Window) -> bool {
    EVENT_THREAD
        .get()
        .and_then(|event_thread| event_thread.cached(window, |cache| cache.focused))
        .unwrap_or_else(|| window.has_focus())
}

pub fn is_minimized(window: &Window) -> Option<bool> {
    EVENT_THREAD
        .get()
        .and_then(|event_thread| {
            event_thread.cached(window, |cache| {
                cache.size.map(|size| size.width == 0 || size.height == 0)
            })
        })
        .or_else(|| window.is_minimized())
}



fn queued_motion(events: &VecDeque<LoopEvent>) -> (f64, f64) {
    events.iter().fold((0.0, 0.0), |(x, y), event| match event {
        LoopEvent::Device(_, DeviceEvent::MouseMotion { delta: (dx, dy) }) => (x + dx, y + dy),
        _ => (x, y),
    })
}

pub fn pending_motion() -> (f64, f64) {
    if let Some(event_thread) = EVENT_THREAD.get() {
        return queued_motion(&lock(&event_thread.render_thread_queue).events);
    }
    #[cfg(windows)]
    {
        horizon_threads::raw_mouse::peek()
    }
    #[cfg(not(windows))]
    {
        (0.0, 0.0)
    }
}



pub fn poll_raw_input_handler() {
    #[cfg(windows)]
    if let Some(error) = horizon_threads::raw_input_handler::poll() {
        log::error!(
            "Horizon: the raw input buffer can't be read ({error}); the mouse uses the system's messages"
        );
    }
}

#[cfg(windows)]
pub fn grab_raw_input(hwnd: Option<isize>) {
    use horizon_threads::raw_input_handler;
    if !raw_input_handler::installed() || raw_input_handler::grabbed_window() == hwnd {
        return;
    }
    on_main_thread(move || match hwnd {
        Some(hwnd) => raw_input_handler::grab(hwnd),
        None => raw_input_handler::release(),
    });
}



#[cfg(test)]
mod tests {
    use super::*;

    fn motion(x: f64) -> LoopEvent {
        LoopEvent::Device(
            DeviceId::dummy(),
            DeviceEvent::MouseMotion { delta: (x, 1.0) },
        )
    }

    #[test]
    fn mouse_motion_adds_up_between_other_events_and_a_grab_clears_it() {
        let (opener, _opened) = mpsc::channel();
        let event_thread = EventThread::new(opener);
        for event in [
            motion(1.0),
            motion(2.0),
            LoopEvent::Window(WindowId::dummy(), WindowEvent::CloseRequested),
            motion(4.0),
        ] {
            event_thread.run_later_on_render_thread(event);
        }
        {
            let queue = lock(&event_thread.render_thread_queue);
            assert_eq!(queue.events.len(), 3);
            assert_eq!(queued_motion(&queue.events), (7.0, 3.0));
            assert!(matches!(
                queue.events[0],
                LoopEvent::Device(_, DeviceEvent::MouseMotion { delta: (3.0, 2.0) })
            ));
        }
        clear_queued_cursor_pos_callbacks(&event_thread);
        assert_eq!(lock(&event_thread.render_thread_queue).events.len(), 1);
    }

    #[test]
    fn a_window_is_asked_to_redraw_once_a_turn() {
        let (opener, _opened) = mpsc::channel();
        let event_thread = EventThread::new(opener);
        event_thread.redraw(WindowId::dummy());
        event_thread.redraw(WindowId::dummy());
        assert_eq!(lock(&event_thread.render_thread_queue).redraws.len(), 1);
    }
}
