use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

pub const MAX_FRAME: usize = 4096;
const MAX_CHARS: usize = 200;
const FRESH: Duration = Duration::from_secs(3);

type Caption = (String, Instant);

static ON: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Caption>> = Mutex::new(None);

pub fn read_frame(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut size = [0; 4];
    from.read_exact(&mut size)?;
    let size = u32::from_ne_bytes(size) as usize;
    if size > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; size];
    from.read_exact(&mut body)?;
    Ok(body)
}

pub fn write_caption(to: &mut impl Write, text: &str) -> io::Result<()> {
    let body = serde_json::json!({ "text": text }).to_string();
    if body.len() > MAX_FRAME {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut frame = (body.len() as u32).to_ne_bytes().to_vec();
    frame.extend(body.as_bytes());
    to.write_all(&frame)
}

pub fn parse(body: &[u8]) -> Option<String> {
    let message: Value = serde_json::from_slice(body).ok()?;
    message.get("text")?.as_str().map(clean)
}

fn hidden(c: char) -> bool {
    matches!(
        c,
        '\u{A7}'
            | '\u{AD}'
            | '\u{61C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{E000}'..='\u{F8FF}'
            | '\u{FEFF}'
            | '\u{E0000}'..
    )
}

fn link(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    word.contains("://") || word.contains("www.")
}

fn clean(text: &str) -> String {
    let text: String = text
        .chars()
        .filter(|c| !hidden(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words: Vec<_> = text.split_whitespace().filter(|w| !link(w)).collect();
    let short: String = words.join(" ").chars().take(MAX_CHARS).collect();
    short.trim_end().to_owned()
}

pub(crate) fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub(crate) fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if !on {
        *last() = None;
    }
    listen();
}

fn last() -> MutexGuard<'static, Option<Caption>> {
    LAST.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn current(now: Instant) -> Option<String> {
    enabled().then(|| fresh(last().as_ref(), now)).flatten()
}

fn fresh(caption: Option<&Caption>, now: Instant) -> Option<String> {
    caption
        .filter(|(text, at)| !text.is_empty() && now.saturating_duration_since(*at) < FRESH)
        .map(|(text, _)| text.clone())
}

#[cfg(not(windows))]
pub(crate) fn listen() {}

#[cfg(windows)]
pub(crate) fn listen() {
    use std::sync::OnceLock;
    use std::thread::{Builder, JoinHandle};
    static LISTENER: OnceLock<Option<JoinHandle<()>>> = OnceLock::new();
    if !enabled() || crate::WORKER.get().is_none() {
        return;
    }
    let listener = LISTENER.get_or_init(|| {
        Builder::new()
            .name("captions".into())
            .spawn(run)
            .inspect_err(|e| log::warn!("captions: no thread: {e}"))
            .ok()
    });
    if let Some(listener) = listener {
        listener.thread().unpark();
    }
}

#[cfg(windows)]
fn run() {
    use std::thread;
    const IDLE: Duration = Duration::from_millis(50);
    const BUSY: Duration = Duration::from_secs(1);
    let mut server = None;
    loop {
        if !enabled() {
            server = None;
            thread::park();
            continue;
        }
        let Some(pipe) = &server else {
            server = crate::pipe::Server::open("").ok();
            if server.is_none() {
                thread::sleep(BUSY);
            }
            continue;
        };
        match pipe.next().and_then(|body| parse(&body)) {
            Some(text) => {
                let mut last = last();
                if enabled() {
                    *last = Some((text, Instant::now()));
                }
            }
            None => thread::sleep(IDLE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_keep_their_order_and_end_with_the_stream() {
        let mut stream = Vec::new();
        write_caption(&mut stream, "one").unwrap();
        write_caption(&mut stream, "deux \u{e9}\"").unwrap();
        assert_eq!(stream[..4], 14u32.to_ne_bytes());
        assert_eq!(&stream[4..18], br#"{"text":"one"}"#);
        let mut from = &stream[..];
        assert_eq!(
            parse(&read_frame(&mut from).unwrap()).as_deref(),
            Some("one")
        );
        assert_eq!(
            parse(&read_frame(&mut from).unwrap()).as_deref(),
            Some("deux \u{e9}\"")
        );
        assert!(read_frame(&mut from).is_err());
        assert!(read_frame(&mut &stream[..10]).is_err());
    }

    #[test]
    fn frames_over_the_limit_are_refused() {
        let frame = |size: usize| {
            let mut frame = (size as u32).to_ne_bytes().to_vec();
            frame.resize(4 + size, b' ');
            frame
        };
        assert_eq!(read_frame(&mut &frame(4096)[..]).unwrap().len(), 4096);
        let error = read_frame(&mut &frame(4097)[..]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(read_frame(&mut &u32::MAX.to_ne_bytes()[..]).is_err());
        assert!(write_caption(&mut Vec::new(), &"a".repeat(4096)).is_err());
    }

    #[test]
    fn only_a_text_message_is_accepted() {
        for body in [
            &b""[..],
            b"text",
            b"\"text\"",
            b"[]",
            b"{}",
            br#"{"text":1}"#,
            br#"{"text":{"a":"b"}}"#,
            br#"{"text":"\ud83d"}"#,
            b"{\"text\":\"\xff\"}",
        ] {
            assert_eq!(parse(body), None);
        }
        assert_eq!(parse(br#"{"text":""}"#).as_deref(), Some(""));
    }

    #[test]
    fn captions_become_short_plain_text() {
        assert_eq!(clean("  a\n\tb \u{0} c  "), "a b c");
        assert_eq!(clean("\u{a7}cred \u{a7}lbold"), "cred lbold");
        assert_eq!(clean("a\u{202e}b\u{200b}c\u{2066}d\u{e000}e"), "abcde");
        assert_eq!(clean("a\u{e0041}\u{e007f}b"), "ab");
        assert_eq!(clean("see https://a.test/x now"), "see now");
        assert_eq!(clean("see WWW.a.test or h\u{200b}ttp://b.test"), "see or");
        assert_eq!(
            clean("\u{65e5}\u{672c}\u{8a9e} \u{e9}t\u{e9}"),
            "\u{65e5}\u{672c}\u{8a9e} \u{e9}t\u{e9}"
        );
        assert_eq!(clean(&"\u{e9}".repeat(900)).chars().count(), 200);
    }

    #[test]
    fn a_caption_goes_away_when_it_stops() {
        let at = Instant::now();
        let caption = ("hello".to_owned(), at);
        let after = |ms| fresh(Some(&caption), at + Duration::from_millis(ms));
        assert_eq!(after(0).as_deref(), Some("hello"));
        assert_eq!(after(2999).as_deref(), Some("hello"));
        assert_eq!(after(3000), None);
        assert_eq!(fresh(Some(&(String::new(), at)), at), None);
        assert_eq!(fresh(None, at), None);
    }
}
