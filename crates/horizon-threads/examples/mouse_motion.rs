#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};

    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEEVENTF_MOVE_NOCOALESCE, MOUSEINPUT,
        SendInput,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetForegroundWindow};

    const USAGE: &str = "usage: mouse_motion <exact window title> <reports per second, 1 to 8000> <seconds, 1 to 600> [steady]";
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, limit: u64| {
        args.get(at)
            .and_then(|n| n.parse::<u64>().ok())
            .filter(|n| (1..=limit).contains(n))
    };
    let (Some(title), Some(rate), Some(seconds)) = (
        args.first().filter(|t| !t.is_empty()),
        number(1, 8000),
        number(2, 600),
    ) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let steady = args.get(3).is_some_and(|word| word == "steady");
    let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let window = unsafe { FindWindowW(std::ptr::null(), wide.as_ptr()) };
    if window.is_null() {
        eprintln!("no window has the title {title:?}");
        std::process::exit(1);
    }
    let in_front = || unsafe { GetForegroundWindow() } == window;
    println!("waiting 30 s at most for {title:?} to be in front");
    let asked = Instant::now();
    while !in_front() {
        if asked.elapsed() > Duration::from_secs(30) {
            eprintln!("the window did not come to the front");
            std::process::exit(1);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let start = Instant::now();
    let total = rate * seconds;
    let (mut sent, mut sum) = (0_u64, 0_i64);
    while sent < total && in_front() {
        if start.elapsed().as_secs_f64() * (rate as f64) < sent as f64 {
            std::thread::yield_now();
            continue;
        }
        let dx = if steady || sent % 2 == 0 { 1 } else { -1 };
        let report = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        if unsafe { SendInput(1, &report, size_of::<INPUT>() as i32) } != 1 {
            eprintln!("Windows refused the input");
            break;
        }
        sent += 1;
        sum += i64::from(dx);
    }
    let elapsed = start.elapsed().as_secs_f64();
    println!(
        "sent {sent} of {total} reports in {elapsed:.2} s ({:.0} per second), sum of x: {sum}",
        sent as f64 / elapsed
    );
}

#[cfg(not(windows))]
fn main() {
    eprintln!("mouse_motion runs only on Windows");
}
