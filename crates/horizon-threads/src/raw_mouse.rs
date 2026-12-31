// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr;

use windows_sys::Win32::UI::Input::{
    GetRawInputBuffer, GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, MOUSE_VIRTUAL_DESKTOP,
    RAWINPUT, RAWINPUTHEADER, RAWMOUSE, RID_INPUT, RIM_TYPEMOUSE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetSystemMetrics, MSG, SM_CXSCREEN, SM_CXVIRTUALSCREEN, SM_CYSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_INPUT,
};

pub(crate) const HEADER: u32 = size_of::<RAWINPUTHEADER>() as u32;
const REPORT: u32 = size_of::<RAWINPUT>() as u32;
pub(crate) const SMALLEST: usize = 32;
pub(crate) const LARGEST: usize = 1024;
pub(crate) const FAILED: u32 = u32::MAX;

thread_local! {
    static MOTION: RefCell<Motion> = const { RefCell::new(Motion::new()) };
    static REPORTS: RefCell<Vec<RAWINPUT>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy)]
struct Screen {
    origin: (i32, i32),
    size: (i32, i32),
}

impl Screen {
    fn of(flags: u16) -> Self {
        let metric = |index| unsafe { GetSystemMetrics(index) };
        if flags & MOUSE_VIRTUAL_DESKTOP != 0 {
            Self {
                origin: (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN)),
                size: (metric(SM_CXVIRTUALSCREEN), metric(SM_CYVIRTUALSCREEN)),
            }
        } else {
            Self {
                origin: (0, 0),
                size: (metric(SM_CXSCREEN), metric(SM_CYSCREEN)),
            }
        }
    }
}

fn mul_div(value: i32, by: i32) -> i32 {
    ((i64::from(value) * i64::from(by) + 32767) / 65535) as i32
}

struct Motion {
    sum: (i64, i64),
    last: Option<(i32, i32)>,
}

impl Motion {
    const fn new() -> Self {
        Self {
            sum: (0, 0),
            last: None,
        }
    }

    fn cursor(&mut self, flags: u16, x: i32, y: i32, screen: impl FnOnce(u16) -> Screen) {
        let (dx, dy) = if flags & MOUSE_MOVE_ABSOLUTE != 0 {
            let screen = screen(flags);
            let at = (
                screen.origin.0 + mul_div(x, screen.size.0),
                screen.origin.1 + mul_div(y, screen.size.1),
            );
            let last = self.last.replace(at).unwrap_or(at);
            (at.0 - last.0, at.1 - last.1)
        } else {
            (x, y)
        };
        self.sum.0 += i64::from(dx);
        self.sum.1 += i64::from(dy);
    }

    fn mouse(&mut self, mouse: &RAWMOUSE) {
        self.cursor(mouse.usFlags, mouse.lLastX, mouse.lLastY, Screen::of);
    }

    fn take(&mut self) -> Option<(f64, f64)> {
        let (x, y) = std::mem::take(&mut self.sum);
        (x != 0 || y != 0).then_some((x as f64, y as f64))
    }
}

pub(crate) fn read(message: &MSG) -> Option<RAWINPUT> {
    let mut report = RAWINPUT::default();
    let mut size = REPORT;
    let read = unsafe {
        GetRawInputData(
            message.lParam as HRAWINPUT,
            RID_INPUT,
            ptr::from_mut(&mut report).cast(),
            &mut size,
            HEADER,
        )
    };
    (read != FAILED && read != 0).then_some(report)
}

pub(crate) fn process_raw_input_buffer(
    reports: &[RAWINPUT],
    count: u32,
    mut process_mouse: impl FnMut(&RAWMOUSE),
) {
    let bytes = size_of_val(reports);
    let start = reports.as_ptr().cast::<u8>();
    let mut offset = 0;
    for _ in 0..count {
        if offset + size_of::<RAWINPUTHEADER>() > bytes {
            break;
        }
        let report = unsafe { start.add(offset) }.cast::<RAWINPUT>();
        let header = unsafe { ptr::read(ptr::addr_of!((*report).header)) };
        if header.dwType == RIM_TYPEMOUSE && offset + size_of::<RAWINPUT>() <= bytes {
            process_mouse(&unsafe { ptr::read(ptr::addr_of!((*report).data.mouse)) });
        }
        offset += (header.dwSize as usize).next_multiple_of(align_of::<RAWINPUT>());
    }
}

fn drain(reports: &mut Vec<RAWINPUT>, motion: &mut Motion) {
    loop {
        let bytes = reports.len() * size_of::<RAWINPUT>();
        let mut size = bytes as u32;
        let count = unsafe { GetRawInputBuffer(reports.as_mut_ptr(), &mut size, HEADER) };
        if count == FAILED {
            if reports.len() >= LARGEST {
                return;
            }
            reports.resize(reports.len() * 2, RAWINPUT::default());
            continue;
        }
        if count == 0 {
            return;
        }
        process_raw_input_buffer(reports, count, |mouse| motion.mouse(mouse));
        if count as usize >= reports.len() && reports.len() < LARGEST {
            reports.resize(reports.len() * 2, RAWINPUT::default());
        }
    }
}

pub fn hook() -> impl FnMut(*const c_void) -> bool + 'static {
    let mut reports = vec![RAWINPUT::default(); SMALLEST];
    move |message| {
        let message = unsafe { &*message.cast::<MSG>() };
        if message.message != WM_INPUT {
            return false;
        }
        let Some(first) = read(message) else {
            return false;
        };
        MOTION.with_borrow_mut(|motion| {
            if first.header.dwType == RIM_TYPEMOUSE {
                motion.mouse(&unsafe { first.data.mouse });
            }
            drain(&mut reports, motion);
        });
        unsafe {
            DefWindowProcW(
                message.hwnd,
                message.message,
                message.wParam,
                message.lParam,
            )
        };
        true
    }
}

pub fn peek() -> (f64, f64) {
    if !crate::raw_input_handler::read_now() {
        REPORTS.with_borrow_mut(|reports| {
            if reports.is_empty() {
                reports.resize(SMALLEST, RAWINPUT::default());
            }
            MOTION.with_borrow_mut(|motion| drain(reports, motion));
        });
    }
    MOTION.with_borrow(|motion| (motion.sum.0 as f64, motion.sum.1 as f64))
}

pub fn take() -> Option<(f64, f64)> {
    MOTION.with_borrow_mut(Motion::take)
}

pub(crate) fn process_cursor(mouse: &RAWMOUSE) {
    MOTION.with_borrow_mut(|motion| motion.mouse(mouse));
}

pub(crate) fn forget() {
    MOTION.with_borrow_mut(|motion| *motion = Motion::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(_: u16) -> Screen {
        Screen {
            origin: (-1920, 0),
            size: (3840, 1080),
        }
    }

    #[test]
    fn relative_reports_add_up_and_leave_nothing_behind() {
        let mut motion = Motion::new();
        for i in 0..8000 {
            motion.cursor(0, if i % 4 == 0 { -1 } else { 1 }, 2, screen);
        }
        assert_eq!(motion.take(), Some((4000.0, 16000.0)));
        assert_eq!(motion.take(), None);
    }

    #[test]
    fn absolute_reports_move_by_their_difference() {
        let mut motion = Motion::new();
        let flags = MOUSE_MOVE_ABSOLUTE | MOUSE_VIRTUAL_DESKTOP;
        motion.cursor(flags, 0, 0, screen);
        assert_eq!(motion.take(), None);
        motion.cursor(flags, 65535, 65535, screen);
        assert_eq!(motion.take(), Some((3840.0, 1080.0)));
        motion.cursor(flags, 65535, 0, screen);
        assert_eq!(motion.take(), Some((0.0, -1080.0)));
    }
}
