#![forbid(unsafe_code)]

#[cfg(windows)]
fn main() {
    use horizon_media::{captions, pipe};

    let mut browser = std::io::stdin().lock();
    while let Ok(body) = captions::read_frame(&mut browser) {
        if let Some(text) = captions::parse(&body) {
            let _ = pipe::send(&text, "");
        }
    }
}

#[cfg(not(windows))]
fn main() {}
