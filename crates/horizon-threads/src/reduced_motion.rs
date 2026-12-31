use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const AGAIN: Duration = Duration::from_secs(5);



pub fn reduced_motion() -> bool {
    static REDUCED: AtomicBool = AtomicBool::new(false);
    static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
    let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    if asked.is_none_or(|at| at.elapsed() >= AGAIN) {
        *asked = Some(Instant::now());
        std::thread::spawn(|| REDUCED.store(ask(), Ordering::Relaxed));
    }
    REDUCED.load(Ordering::Relaxed)
}



#[cfg(windows)]
fn ask() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut animate: i32 = 1;
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&raw mut animate).cast(),
            0,
        )
    };
    read != 0 && animate == 0
}

#[cfg(target_os = "macos")]
fn ask() -> bool {
    prints(
        "defaults",
        &["read", "com.apple.universalaccess", "reduceMotion"],
        "1",
    )
}

#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
fn ask() -> bool {
    prints(
        "gsettings",
        &["get", "org.gnome.desktop.interface", "enable-animations"],
        "false",
    )
}

#[cfg(not(any(
    windows,
    target_os = "macos",
    all(unix, not(target_vendor = "apple"), not(target_os = "android"))
)))]
fn ask() -> bool {
    false
}

#[cfg(any(
    target_os = "macos",
    all(unix, not(target_vendor = "apple"), not(target_os = "android"))
))]
fn prints(tool: &str, args: &[&str], answer: &str) -> bool {
    std::process::Command::new(tool)
        .args(args)
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == answer)
}
