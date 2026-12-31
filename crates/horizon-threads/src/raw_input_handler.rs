// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce
// Translated from Ixeris, https://github.com/decce6/Ixeris
// Commit e8a9ebee34ec5c9c420e070e888b5d500d744833
// Sources: RawInputHandlerGlfwWin32.java, RawInputDevice.java, KeyboardStateHelper.java

use std::cell::RefCell;
use std::ffi::c_void;
use std::io;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetActiveWindow, GetKeyboardState, SetFocus, SetKeyboardState, VK_LBUTTON, VK_MBUTTON,
    VK_RBUTTON,
};
use windows_sys::Win32::UI::Input::{
    GetRawInputBuffer, GetRegisteredRawInputDevices, RAWINPUT, RAWINPUTDEVICE, RAWMOUSE,
    RIDEV_NOLEGACY, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DispatchMessageW, GetClientRect, GetSystemMetrics, MSG, PostMessageW,
    RI_MOUSE_BUTTON_4_DOWN, RI_MOUSE_BUTTON_4_UP, RI_MOUSE_BUTTON_5_DOWN, RI_MOUSE_BUTTON_5_UP,
    RI_MOUSE_HWHEEL, RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_LEFT_BUTTON_UP,
    RI_MOUSE_MIDDLE_BUTTON_DOWN, RI_MOUSE_MIDDLE_BUTTON_UP, RI_MOUSE_RIGHT_BUTTON_DOWN,
    RI_MOUSE_RIGHT_BUTTON_UP, RI_MOUSE_WHEEL, SM_SWAPBUTTON, SetCursorPos, WM_INPUT,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NULL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP, XBUTTON1,
    XBUTTON2,
};

use crate::raw_mouse::{self, FAILED, HEADER, LARGEST, SMALLEST};

const FIND_MESSAGE_MAXIMUM_RECURSION: u32 = 15;
const GENERIC_DESKTOP: u16 = 1;
const MOUSE: u16 = 2;
const DEVICE: u32 = size_of::<RAWINPUTDEVICE>() as u32;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static GRABBED_WINDOW: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static HANDLER: RefCell<RawInputHandler> = const { RefCell::new(RawInputHandler::new()) };
}



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageOptimizationStrategy {
    Unoptimized,
    NoLegacy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Message {
    message: u32,
    wparam: usize,
}

struct RawInputHandler {
    message_optimization_strategy: MessageOptimizationStrategy,
    raw_input: Vec<RAWINPUT>,
    messages: Vec<Message>,
    hwnd: isize,
    previous_device: Option<RAWINPUTDEVICE>,
    last_cursor_pos: (i32, i32),
    find_message_recursion_guard: u32,
    grabbed: bool,
    lost_focus: bool,
    unsupported: bool,
    error: Option<io::Error>,
}



fn register(device: &RAWINPUTDEVICE) -> bool {
    unsafe { RegisterRawInputDevices(device, 1, DEVICE) != 0 }
}

fn registered_mouse() -> Option<RAWINPUTDEVICE> {
    let mut count = 0;
    unsafe { GetRegisteredRawInputDevices(ptr::null_mut(), &mut count, DEVICE) };
    let mut devices = vec![RAWINPUTDEVICE::default(); count as usize];
    let read = unsafe { GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, DEVICE) };
    if read == FAILED {
        return None;
    }
    devices
        .into_iter()
        .take(read as usize)
        .find(|device| device.usUsagePage == GENERIC_DESKTOP && device.usUsage == MOUSE)
}

fn consider_swap_buttons(message: u32, swap: bool) -> u32 {
    match message {
        WM_LBUTTONDOWN if swap => WM_RBUTTONDOWN,
        WM_LBUTTONUP if swap => WM_RBUTTONUP,
        WM_RBUTTONDOWN if swap => WM_LBUTTONDOWN,
        WM_RBUTTONUP if swap => WM_LBUTTONUP,
        message => message,
    }
}

fn update_message_button_state(message: u32) {
    let (key, state) = match message {
        WM_LBUTTONDOWN => (VK_LBUTTON, 1 << 7),
        WM_LBUTTONUP => (VK_LBUTTON, 0),
        WM_MBUTTONDOWN => (VK_MBUTTON, 1 << 7),
        WM_MBUTTONUP => (VK_MBUTTON, 0),
        WM_RBUTTONDOWN => (VK_RBUTTON, 1 << 7),
        WM_RBUTTONUP => (VK_RBUTTON, 0),
        _ => return,
    };
    let mut keys = [0u8; 256];
    unsafe {
        if GetKeyboardState(keys.as_mut_ptr()) != 0 {
            keys[usize::from(key)] = state;
            SetKeyboardState(keys.as_ptr());
        }
    }
}



impl RawInputHandler {
    const fn new() -> Self {
        Self {
            message_optimization_strategy: MessageOptimizationStrategy::NoLegacy,
            raw_input: Vec::new(),
            messages: Vec::new(),
            hwnd: 0,
            previous_device: None,
            last_cursor_pos: (0, 0),
            find_message_recursion_guard: 0,
            grabbed: false,
            lost_focus: false,
            unsupported: false,
            error: None,
        }
    }

    fn window(&self) -> HWND {
        self.hwnd as HWND
    }

    fn create_buffer(&mut self, size: usize) {
        self.raw_input.resize(size, RAWINPUT::default());
    }

    fn grow_buffer(&mut self) {
        self.create_buffer((self.raw_input.len() * 2).min(LARGEST));
    }

    fn grab(&mut self, hwnd: isize) {
        if self.grabbed && self.hwnd != hwnd {
            self.release();
        }
        if self.unsupported || self.grabbed {
            return;
        }
        self.hwnd = hwnd;
        self.grabbed = true;
        self.lost_focus = false;
        self.previous_device = registered_mouse();
        let no_legacy = self.message_optimization_strategy == MessageOptimizationStrategy::NoLegacy;
        let registered = register(&RAWINPUTDEVICE {
            usUsagePage: GENERIC_DESKTOP,
            usUsage: MOUSE,
            dwFlags: if no_legacy { RIDEV_NOLEGACY } else { 0 },
            hwndTarget: self.window(),
        });
        if !registered {
            self.set_unsupported();
        }
        raw_mouse::forget();
    }

    fn release(&mut self) {
        if !self.grabbed {
            return;
        }
        self.grabbed = false;
        let restored = self
            .previous_device
            .take()
            .is_some_and(|device| register(&device));
        if !restored {
            register(&RAWINPUTDEVICE {
                usUsagePage: GENERIC_DESKTOP,
                usUsage: MOUSE,
                dwFlags: RIDEV_REMOVE,
                hwndTarget: ptr::null_mut(),
            });
        }
        self.handle_raw_input();
        raw_mouse::forget();
    }

    fn set_unsupported(&mut self) {
        if !self.unsupported {
            self.unsupported = true;
            self.error = Some(io::Error::last_os_error());
            self.release();
        }
    }

    fn handle_raw_input(&mut self) {
        let mut total_count = 0;
        loop {
            let mut size = size_of_val(self.raw_input.as_slice()) as u32;
            let count =
                unsafe { GetRawInputBuffer(self.raw_input.as_mut_ptr(), &mut size, HEADER) };
            if count == FAILED {
                if self.raw_input.len() < LARGEST {
                    self.grow_buffer();
                } else {
                    self.set_unsupported();
                }
                return;
            }
            if count == 0 {
                break;
            }
            total_count += count as usize;
            let raw_input = std::mem::take(&mut self.raw_input);
            raw_mouse::process_raw_input_buffer(&raw_input, count, |mouse| {
                self.process_mouse(mouse);
            });
            self.raw_input = raw_input;
        }
        if total_count > self.raw_input.len() {
            self.create_buffer(total_count.min(LARGEST));
        }
    }

    fn process_mouse(&mut self, mouse: &RAWMOUSE) {
        raw_mouse::process_cursor(mouse);
        if mouse.lLastX != 0 || mouse.lLastY != 0 {
            self.last_cursor_pos = (i32::MIN, i32::MIN);
        }
        let buttons = unsafe { mouse.Anonymous.Anonymous };
        let button_flags = u32::from(buttons.usButtonFlags);
        if button_flags != 0 {
            let swap = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
            self.process_mouse_button(button_flags, swap);
            self.process_scroll(button_flags, buttons.usButtonData);
        }
    }

    fn process_mouse_button(&mut self, button_flags: u32, swap: bool) {
        let first = usize::from(XBUTTON1) << 16;
        let second = usize::from(XBUTTON2) << 16;
        for (flag, message, wparam) in [
            (RI_MOUSE_LEFT_BUTTON_DOWN, WM_LBUTTONDOWN, 0),
            (RI_MOUSE_LEFT_BUTTON_UP, WM_LBUTTONUP, 0),
            (RI_MOUSE_RIGHT_BUTTON_DOWN, WM_RBUTTONDOWN, 0),
            (RI_MOUSE_RIGHT_BUTTON_UP, WM_RBUTTONUP, 0),
            (RI_MOUSE_MIDDLE_BUTTON_DOWN, WM_MBUTTONDOWN, 0),
            (RI_MOUSE_MIDDLE_BUTTON_UP, WM_MBUTTONUP, 0),
            (RI_MOUSE_BUTTON_4_DOWN, WM_XBUTTONDOWN, first),
            (RI_MOUSE_BUTTON_4_UP, WM_XBUTTONUP, first),
            (RI_MOUSE_BUTTON_5_DOWN, WM_XBUTTONDOWN, second),
            (RI_MOUSE_BUTTON_5_UP, WM_XBUTTONUP, second),
        ] {
            if button_flags & flag != 0 {
                self.messages.push(Message {
                    message: consider_swap_buttons(message, swap),
                    wparam,
                });
            }
        }
    }

    fn process_scroll(&mut self, button_flags: u32, button_data: u16) {
        let wparam = usize::from(button_data) << 16;
        for (flag, message) in [
            (RI_MOUSE_WHEEL, WM_MOUSEWHEEL),
            (RI_MOUSE_HWHEEL, WM_MOUSEHWHEEL),
        ] {
            if button_flags & flag != 0 {
                self.messages.push(Message { message, wparam });
            }
        }
    }

    fn center_cursor(&mut self) {
        let mut rect = RECT::default();
        unsafe { GetClientRect(self.window(), &mut rect) };
        let center = (rect.right / 2, rect.bottom / 2);
        if self.last_cursor_pos != center {
            self.last_cursor_pos = center;
            let mut point = POINT {
                x: center.0,
                y: center.1,
            };
            unsafe {
                ClientToScreen(self.window(), &mut point);
                SetCursorPos(point.x, point.y);
            }
        }
    }

    fn process_message(&mut self, message: &MSG) -> bool {
        if message.message == WM_INPUT && message.hwnd == self.window() && self.grabbed {
            if let Some(first) = raw_mouse::read(message)
                && first.header.dwType == RIM_TYPEMOUSE
            {
                self.process_mouse(&unsafe { first.data.mouse });
            }
            unsafe {
                DefWindowProcW(
                    message.hwnd,
                    message.message,
                    message.wParam,
                    message.lParam,
                )
            };
            self.find_message_recursion_guard += 1;
            if self.find_message_recursion_guard <= FIND_MESSAGE_MAXIMUM_RECURSION {
                self.handle_raw_input();
            }
            return true;
        }
        self.find_message_recursion_guard = 0;
        self.grabbed
            && self.message_optimization_strategy != MessageOptimizationStrategy::NoLegacy
            && matches!(
                message.message,
                WM_MOUSEMOVE
                    | WM_MOUSEHWHEEL
                    | WM_MOUSEWHEEL
                    | WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | WM_MBUTTONDOWN
                    | WM_MBUTTONUP
                    | WM_RBUTTONDOWN
                    | WM_RBUTTONUP
                    | WM_XBUTTONDOWN
                    | WM_XBUTTONUP
            )
    }
}



fn dispatch_messages() -> bool {
    let (mut messages, hwnd) = HANDLER.with_borrow_mut(|handler| {
        (std::mem::take(&mut handler.messages), handler.window())
    });
    if messages.is_empty() {
        HANDLER.with_borrow_mut(|handler| handler.messages = messages);
        return false;
    }
    for Message { message, wparam } in messages.drain(..) {
        let raw = MSG {
            hwnd,
            message,
            wParam: wparam,
            ..MSG::default()
        };
        unsafe { DispatchMessageW(&raw) };
        update_message_button_state(message);
        if HANDLER.with_borrow_mut(|handler| std::mem::take(&mut handler.lost_focus)) {
            unsafe { SetFocus(hwnd) };
        }
    }
    HANDLER.with_borrow_mut(|handler| {
        if handler.messages.is_empty() {
            handler.messages = messages;
        }
    });
    true
}

fn dispatch_messages_inside_an_event() {
    if dispatch_messages() {
        let hwnd = HANDLER.with_borrow(RawInputHandler::window);
        unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) };
    }
}



pub fn hook(
    message_optimization_strategy: MessageOptimizationStrategy,
) -> impl FnMut(*const c_void) -> bool + 'static {
    HANDLER.with_borrow_mut(|handler| {
        handler.message_optimization_strategy = message_optimization_strategy;
        handler.create_buffer(SMALLEST);
    });
    INSTALLED.store(true, Ordering::Release);
    move |message| {
        let message = unsafe { &*message.cast::<MSG>() };
        let processed = HANDLER.with_borrow_mut(|handler| handler.process_message(message));
        dispatch_messages();
        processed
    }
}

pub(crate) fn read_now() -> bool {
    if !installed() {
        return false;
    }
    let waiting = HANDLER.with_borrow_mut(|handler| {
        if handler.grabbed {
            handler.handle_raw_input();
        }
        (!handler.messages.is_empty()).then(|| handler.window())
    });
    if let Some(hwnd) = waiting {
        unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) };
    }
    true
}

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

pub fn grabbed_window() -> Option<isize> {
    Some(GRABBED_WINDOW.load(Ordering::Acquire)).filter(|hwnd| *hwnd != 0)
}

pub fn grab(hwnd: isize) {
    GRABBED_WINDOW.store(hwnd, Ordering::Release);
    HANDLER.with_borrow_mut(|handler| handler.grab(hwnd));
    dispatch_messages_inside_an_event();
}

pub fn release() {
    GRABBED_WINDOW.store(0, Ordering::Release);
    HANDLER.with_borrow_mut(RawInputHandler::release);
    dispatch_messages_inside_an_event();
}

pub fn poll() -> Option<io::Error> {
    if !installed() {
        return None;
    }
    HANDLER.with_borrow_mut(|handler| {
        handler.find_message_recursion_guard = 0;
        if handler.grabbed {
            if unsafe { GetActiveWindow() } == handler.window() {
                handler.center_cursor();
            } else {
                handler.lost_focus = true;
            }
        }
        handler.error.take()
    })
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_and_wheels_become_window_messages() {
        let mut handler = RawInputHandler::new();
        handler.process_mouse_button(RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_BUTTON_5_UP, false);
        handler.process_scroll(RI_MOUSE_WHEEL, (-120i16) as u16);
        let expected = [
            (WM_LBUTTONDOWN, 0),
            (WM_XBUTTONUP, 2 << 16),
            (WM_MOUSEWHEEL, usize::from((-120i16) as u16) << 16),
        ]
        .map(|(message, wparam)| Message { message, wparam });
        assert_eq!(handler.messages, expected);
    }

    #[test]
    fn swapped_buttons_change_only_left_and_right() {
        assert_eq!(consider_swap_buttons(WM_LBUTTONDOWN, true), WM_RBUTTONDOWN);
        assert_eq!(consider_swap_buttons(WM_RBUTTONUP, true), WM_LBUTTONUP);
        assert_eq!(consider_swap_buttons(WM_MBUTTONUP, true), WM_MBUTTONUP);
        assert_eq!(consider_swap_buttons(WM_LBUTTONUP, false), WM_LBUTTONUP);
    }

    #[test]
    fn the_buffer_doubles_up_to_its_limit() {
        let mut handler = RawInputHandler::new();
        handler.create_buffer(SMALLEST);
        for _ in 0..10 {
            handler.grow_buffer();
        }
        assert_eq!(handler.raw_input.len(), LARGEST);
    }
}
