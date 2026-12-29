#![forbid(unsafe_code)]

pub mod lrc;
mod lrclib;
#[cfg(windows)]
mod smtc;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use horizon_platform::hooks::{self, Hooks, seat};
use horizon_platform::hud::{self, Canvas, Corner};
use horizon_platform::pages::{Act, Label, Page, Place, Row};
use horizon_platform::settings::Store;

use lrclib::Fetched;
#[cfg(windows)]
use smtc::Player;

const POLL: Duration = Duration::from_millis(500);
const SETTLE: Duration = Duration::from_secs(1);
const KEY: &str = "mediaPlayer";

#[derive(Clone, Debug)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub duration: Duration,
    pub position: Duration,
    pub at: Instant,
    pub rate: f64,
    pub lyrics: Arc<Vec<lrc::Line>>,
}

impl NowPlaying {
    pub fn position_at(&self, now: Instant) -> Duration {
        let mut position = self.position;
        if self.playing && self.rate.is_finite() {
            let elapsed = now.saturating_duration_since(self.at).as_secs_f64();
            position += Duration::from_secs_f64(elapsed * self.rate.clamp(0.0, 16.0));
        }
        if self.duration.is_zero() {
            position
        } else {
            position.min(self.duration)
        }
    }

    pub fn line_at(&self, now: Instant) -> Option<&str> {
        lrc::current(&self.lyrics, self.position_at(now)).map(|l| l.text.as_str())
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Play,
    Pause,
    Next,
    Seek(Duration),
}

enum Msg {
    Wake,
    Command(Command),
    Lyrics(Song, Fetched),
}

type Song = (String, String);

static ON: AtomicBool = AtomicBool::new(false);
static NOW: Mutex<Option<NowPlaying>> = Mutex::new(None);
static WORKER: OnceLock<Sender<Msg>> = OnceLock::new();

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if !on {
        *lock() = None;
    }
    post(Msg::Wake);
}

pub fn now_playing() -> Option<NowPlaying> {
    enabled().then(|| lock().clone()).flatten()
}

pub fn send(command: Command) {
    post(Msg::Command(command));
}

fn post(msg: Msg) {
    if let Some(worker) = WORKER.get() {
        let _ = worker.send(msg);
    }
}

fn lock() -> std::sync::MutexGuard<'static, Option<NowPlaying>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner())
}

fn start() {
    let (sender, receiver) = mpsc::channel();
    if WORKER.set(sender).is_ok()
        && let Err(e) = std::thread::Builder::new()
            .name("media".into())
            .spawn(move || run(receiver))
    {
        log::warn!("media: no thread: {e}");
    }
}

#[cfg(not(windows))]
#[derive(Default)]
struct Player;

#[cfg(not(windows))]
impl Player {
    fn poll(&mut self) -> Option<NowPlaying> {
        None
    }
    fn command(&mut self, _command: Command) {}
}

struct Lyrics {
    song: Song,
    since: Instant,
    lines: Arc<Vec<lrc::Line>>,
    wanted: bool,
}

fn run(receiver: Receiver<Msg>) {
    let mut player = Player::default();
    let mut lyrics: Option<Lyrics> = None;
    let mut not_before = Instant::now();
    loop {
        let msg = if enabled() {
            receiver.recv_timeout(POLL)
        } else {
            receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match msg {
            Ok(Msg::Command(command)) if enabled() => player.command(command),
            Ok(Msg::Lyrics(song, fetched)) => {
                if let Fetched::RetryAfter(wait) = fetched {
                    not_before = not_before.max(Instant::now() + wait);
                }
                if let Some(l) = lyrics.as_mut().filter(|l| l.song == song) {
                    match fetched {
                        Fetched::Lines(lines) => l.lines = Arc::new(lines),
                        Fetched::RetryAfter(_) => l.wanted = true,
                        Fetched::Failed => {}
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
            _ => {}
        }
        if !enabled() {
            lyrics = None;
            continue;
        }
        let mut track = player.poll();
        if let Some(track) = &mut track {
            let song = (track.title.clone(), track.artist.clone());
            if lyrics.as_ref().is_none_or(|l| l.song != song) {
                lyrics = Some(Lyrics {
                    wanted: !song.1.is_empty(),
                    song,
                    since: Instant::now(),
                    lines: Default::default(),
                });
            }
            if let Some(l) = &mut lyrics {
                let now = Instant::now();
                if l.wanted
                    && track.playing
                    && now >= not_before
                    && now.duration_since(l.since) >= SETTLE
                {
                    l.wanted = false;
                    fetch(l.song.clone(), track.duration);
                }
                track.lyrics = l.lines.clone();
            }
        }
        let mut now = lock();
        if enabled() {
            *now = track;
        }
    }
}

fn fetch(song: Song, duration: Duration) {
    let spawned = std::thread::Builder::new()
        .name("lyrics".into())
        .spawn(move || {
            if enabled() {
                let fetched = lrclib::fetch(&song.0, &song.1, duration);
                post(Msg::Lyrics(song, fetched));
            }
        });
    if let Err(e) = spawned {
        log::warn!("lyrics: no thread: {e}");
    }
}

pub static HOOKS: Media = Media;
pub struct Media;

impl Hooks for Media {
    fn client_started(&self, client: &hooks::Client) {
        if !client.automated {
            start();
        }
    }
}

pub static LANG: &horizon_platform::lang::Files = &[
    ("en_us", include_str!("../assets/lang/en_us.json")),
    ("fr_fr", include_str!("../assets/lang/fr_fr.json")),
];

fn first_player() -> bool {
    seat() == 0
}

pub static SETTING: Setting = Setting;
pub struct Setting;

impl Store for Setting {
    fn file(&self) -> &'static str {
        "horizon-extras.txt"
    }
    fn owns(&self, key: &str) -> bool {
        key == KEY
    }
    fn defaults(&self) {
        if first_player() {
            set_enabled(false);
        }
    }
    fn load(&self, _key: &str, value: &str) {
        if let Ok(on) = value.parse()
            && first_player()
        {
            set_enabled(on);
        }
    }
    fn save(&self, line: &mut dyn FnMut(&str, &str)) {
        if first_player() {
            line(KEY, if enabled() { "true" } else { "false" });
        }
    }
    fn is_default(&self) -> bool {
        !enabled() || !first_player()
    }
}

pub static SECTION: Section = Section;
pub struct Section;

impl Page for Section {
    fn id(&self) -> &'static str {
        "horizon-media.extras"
    }
    fn title(&self) -> &'static str {
        "horizon.media.header"
    }
    fn place(&self) -> Place {
        Place::Extras
    }
    fn rows(&self, rows: &mut Vec<Row>) {
        if cfg!(windows) && first_player() {
            rows.push(Row::Toggle {
                label: "horizon.media.enabled",
                on: enabled(),
            });
        }
    }
    fn act(&self, row: usize, act: Act) {
        if row == 0 && first_player() && matches!(act, Act::Press | Act::PressBack) {
            set_enabled(!enabled());
        }
    }
    fn tooltip(&self, _row: usize) -> Option<Label> {
        Some(Label::Key("horizon.media.enabled.tooltip"))
    }
}

pub static CENTER: Center = Center;
pub struct Center;

static SEEK: Mutex<Option<f32>> = Mutex::new(None);

fn seek() -> std::sync::MutexGuard<'static, Option<f32>> {
    SEEK.lock().unwrap_or_else(|e| e.into_inner())
}

fn clock(at: Duration) -> String {
    format!("{}:{:02}", at.as_secs() / 60, at.as_secs() % 60)
}

fn track_rows(track: Option<&NowPlaying>, seek: Option<f32>, now: Instant, rows: &mut Vec<Row>) {
    let playing = track.is_some_and(|t| t.playing);
    let shown = |text: &str| Label::Value(text.to_owned());
    rows.push(Row::read(
        "horizon.media.track",
        track.map_or(Label::Key("horizon.media.nothing"), |t| shown(&t.title)),
    ));
    rows.push(Row::read(
        "horizon.media.artist",
        shown(track.map_or("", |t| &t.artist)),
    ));
    let toggle = if playing {
        "horizon.media.pause"
    } else {
        "horizon.media.play"
    };
    rows.push(Row::button(toggle).active(track.is_some()));
    rows.push(Row::button("horizon.media.next").active(track.is_some()));
    let Some(track) = track else {
        return;
    };
    let position = Duration::from_secs(track.position_at(now).as_secs());
    let label = "horizon.media.position";
    if track.duration.is_zero() {
        rows.push(Row::read(label, Label::Value(clock(position))));
    } else {
        let value = seek.unwrap_or(position.as_secs_f32() / track.duration.as_secs_f32());
        let at = track.duration.mul_f32(value.clamp(0.0, 1.0));
        rows.push(Row::Slider {
            label,
            value,
            text: Label::Value(format!("{} / {}", clock(at), clock(track.duration))),
        });
    }
    if let Some(line) = track.line_at(now).filter(|l| !l.is_empty()) {
        rows.push(Row::read("horizon.media.lyrics", shown(line)));
    }
}

fn command(row: usize, act: &Act, track: &NowPlaying, seek: Option<f32>) -> Option<Command> {
    match (row, act) {
        (3, Act::Press | Act::PressBack) if track.playing => Some(Command::Pause),
        (3, Act::Press | Act::PressBack) => Some(Command::Play),
        (4, Act::Press | Act::PressBack) => Some(Command::Next),
        (5, Act::Submit) => {
            seek.map(|at| Command::Seek(track.duration.mul_f32(at.clamp(0.0, 1.0))))
        }
        _ => None,
    }
}

impl Page for Center {
    fn id(&self) -> &'static str {
        "horizon-media.center"
    }
    fn title(&self) -> &'static str {
        "horizon.media.header"
    }
    fn place(&self) -> Place {
        Place::Center
    }
    fn rows(&self, rows: &mut Vec<Row>) {
        if !cfg!(windows) || !first_player() {
            return;
        }
        SECTION.rows(rows);
        if enabled() {
            track_rows(now_playing().as_ref(), *seek(), Instant::now(), rows);
        }
    }
    fn act(&self, row: usize, act: Act) {
        if row == 0 {
            return SECTION.act(row, act);
        }
        if let (5, Act::Slide(at)) = (row, &act) {
            *seek() = Some(*at);
            return;
        }
        let at = seek().take();
        if let Some(command) = now_playing().and_then(|track| command(row, &act, &track, at)) {
            send(command);
        }
    }
    fn tooltip(&self, row: usize) -> Option<Label> {
        let track = now_playing();
        match row {
            0 => SECTION.tooltip(row),
            1 => track.map(|t| Label::Value(t.title)),
            2 => track.map(|t| Label::Value(t.artist)),
            6 => track?
                .line_at(Instant::now())
                .map(|line| Label::Value(line.to_owned())),
            _ => None,
        }
    }
}

pub static HUD: Hud = Hud;
pub struct Hud;

impl hud::Layer for Hud {
    fn draw(&self, canvas: &mut dyn Canvas) {
        let Some(track) = now_playing().filter(|t| t.playing) else {
            return;
        };
        let max = canvas.size().0 / 2.0;
        let mut name = track.title.clone();
        if !track.artist.is_empty() {
            name = format!("{name} - {}", track.artist);
        }
        let mut lines = vec![(fit(canvas, &name, max), 0xFFAA_AAAA)];
        if let Some(line) = track.line_at(Instant::now()).filter(|l| !l.is_empty()) {
            lines.push((fit(canvas, line, max), 0xFFFF_FFFF));
        }
        let w = lines
            .iter()
            .map(|(text, _)| canvas.text_width(text))
            .fold(0.0, f32::max)
            + 4.0;
        let h = 10.0 * lines.len() as f32 + 2.0;
        let Some((x, y)) = canvas.place(Corner::TopLeft, w, h) else {
            return;
        };
        canvas.fill(x, y, w, h, 0x7800_0000);
        for (i, (text, argb)) in lines.iter().enumerate() {
            canvas.text(x + 2.0, y + 2.0 + 10.0 * i as f32, text, *argb, true);
        }
    }
}

fn fit(canvas: &dyn Canvas, text: &str, max: f32) -> String {
    let mut out: String = text.chars().take(128).collect();
    while canvas.text_width(&out) > max && out.pop().is_some() {}
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_is_interpolated_between_updates() {
        let at = Instant::now();
        let secs = Duration::from_secs;
        let mut track = NowPlaying {
            title: "t".into(),
            artist: "a".into(),
            playing: true,
            duration: secs(100),
            position: secs(10),
            at,
            rate: 1.0,
            lyrics: Arc::new(lrc::parse("[00:00.00]one\n[00:15.00]two")),
        };
        assert_eq!(track.position_at(at), secs(10));
        assert_eq!(track.position_at(at + secs(4)), secs(14));
        assert_eq!(track.line_at(at + secs(4)), Some("one"));
        assert_eq!(track.line_at(at + secs(5)), Some("two"));
        assert_eq!(track.position_at(at + secs(500)), secs(100));
        track.rate = 2.0;
        assert_eq!(track.position_at(at + secs(4)), secs(18));
        track.rate = f64::NAN;
        assert_eq!(track.position_at(at + secs(4)), secs(10));
        track.rate = 1.0;
        track.playing = false;
        assert_eq!(track.position_at(at + secs(4)), secs(10));
    }

    #[test]
    fn the_card_follows_the_track_and_seeks_once() {
        let at = Instant::now();
        let mut rows = Vec::new();
        track_rows(None, None, at, &mut rows);
        let idle = rows
            .iter()
            .filter(|r| matches!(r, Row::Button { active, .. } if !active));
        assert_eq!(idle.count(), 2);
        let track = NowPlaying {
            title: "t".into(),
            artist: "a".into(),
            playing: true,
            duration: Duration::from_secs(200),
            position: Duration::from_secs(50),
            at,
            rate: 1.0,
            lyrics: Arc::new(lrc::parse("[00:10.00]line")),
        };
        rows.clear();
        track_rows(Some(&track), None, at, &mut rows);
        assert_eq!(rows[2], Row::button("horizon.media.pause"));
        let text = Label::Value("0:50 / 3:20".into());
        assert!(
            matches!(&rows[4], Row::Slider { value, text: t, .. } if *value == 0.25 && *t == text)
        );
        assert_eq!(
            rows[5],
            Row::read("horizon.media.lyrics", Label::Value("line".into()))
        );
        assert!(command(5, &Act::Slide(0.5), &track, Some(0.5)).is_none());
        let seek = command(5, &Act::Submit, &track, Some(0.5));
        assert!(matches!(seek, Some(Command::Seek(to)) if to == Duration::from_secs(100)));
        assert!(matches!(
            command(3, &Act::Press, &track, None),
            Some(Command::Pause)
        ));
    }
}
