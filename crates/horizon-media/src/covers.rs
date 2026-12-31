use std::sync::OnceLock;
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use horizon_theme::cover::Swatch;
use horizon_theme::style;

use crate::{NowPlaying, Player, Song};

const POLL: Duration = Duration::from_secs(2);
const TRIES: [Duration; 3] = [
    Duration::from_millis(800),
    Duration::from_secs(3),
    Duration::from_secs(8),
];
const GRACE: Duration = Duration::from_secs(3);



static FOLLOWER: OnceLock<Option<Thread>> = OnceLock::new();

pub const fn available() -> bool {
    cfg!(windows)
}

pub fn follow(on: bool) {
    let on = on && available();
    style::set_album_wanted(on);
    if !on {
        return;
    }
    let follower = FOLLOWER.get_or_init(|| {
        thread::Builder::new()
            .name("covers".into())
            .spawn(watch)
            .map(|handle| handle.thread().clone())
            .map_err(|e| log::warn!("covers: no thread: {e}"))
            .ok()
    });
    if let Some(follower) = follower {
        follower.unpark();
    }
}

fn watch() {
    let mut player = Player::default();
    let mut covers = Covers::default();
    loop {
        if style::album_wanted() {
            let track = player.poll();
            covers.update(&mut player, track.as_ref());
            thread::park_timeout(POLL);
        } else {
            thread::park();
        }
    }
}



#[derive(Default)]
pub(crate) struct Covers {
    song: Option<(Song, Instant)>,
    heard: Option<Instant>,
    tries: usize,
    found: bool,
    pixels: Option<Vec<u8>>,
    swatch: Option<Swatch>,
}

impl Covers {
    pub(crate) fn update(&mut self, player: &mut Player, track: Option<&NowPlaying>) {
        if !style::album_wanted() {
            self.forget();
            return;
        }
        let playing = track.filter(|t| t.playing);
        let swatch = self.step(playing, Instant::now(), || player.cover());
        style::set_album(swatch);
    }

    pub(crate) fn forget(&mut self) {
        if self.song.is_some() {
            *self = Self::default();
            style::set_album(None);
        }
    }

    fn step(
        &mut self,
        playing: Option<&NowPlaying>,
        now: Instant,
        read: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Swatch> {
        let Some(track) = playing else {
            if self
                .heard
                .is_none_or(|heard| now.saturating_duration_since(heard) >= GRACE)
            {
                *self = Self::default();
            }
            return self.swatch;
        };
        self.heard = Some(now);
        let same = self
            .song
            .as_ref()
            .is_some_and(|((title, artist), _)| *title == track.title && *artist == track.artist);
        if !same {
            self.song = Some(((track.title.clone(), track.artist.clone()), now));
            self.tries = 0;
            self.found = false;
        }



        let since = self.song.as_ref().map_or(now, |(_, since)| *since);
        let due = TRIES
            .get(self.tries)
            .is_some_and(|wait| now.saturating_duration_since(since) >= *wait);
        if self.found || !due {
            return self.swatch;
        }
        self.tries += 1;
        match read() {
            Some(pixels) if self.pixels.as_ref() != Some(&pixels) => {
                self.swatch = Swatch::from_cover(&pixels);
                self.pixels = Some(pixels);
                self.found = true;
            }
            None if self.tries == TRIES.len() => {
                self.swatch = None;
                self.pixels = None;
            }
            _ => {}
        }
        self.swatch
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str, at: Instant) -> NowPlaying {
        NowPlaying {
            title: title.into(),
            artist: "a".into(),
            playing: true,
            duration: Duration::ZERO,
            position: Duration::ZERO,
            at,
            rate: 1.0,
            lyrics: Default::default(),
        }
    }



    #[test]
    fn a_cover_is_read_once_and_a_late_one_is_awaited() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let red = || Some([200, 30, 40, 255].repeat(64));
        let blue = || Some([30, 60, 200, 255].repeat(64));
        let mut covers = Covers::default();
        let one = track("one", start);
        assert_eq!(covers.step(Some(&one), start, || unreachable!()), None);
        let first = covers.step(Some(&one), at(1), red);
        assert!(first.is_some());
        assert_eq!(covers.step(Some(&one), at(9), || unreachable!()), first);

        let two = track("two", start);
        assert_eq!(covers.step(Some(&two), at(10), || unreachable!()), first);
        assert_eq!(covers.step(Some(&two), at(11), red), first);
        let second = covers.step(Some(&two), at(13), blue);
        assert!(second.is_some() && second != first);

        assert_eq!(covers.step(None, at(14), || unreachable!()), second);
        assert_eq!(covers.step(None, at(20), || unreachable!()), None);
    }



    #[test]
    fn a_track_without_a_cover_falls_back() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut covers = Covers::default();
        let one = track("one", start);
        covers.step(Some(&one), start, || None);
        assert!(
            covers
                .step(Some(&one), at(1), || Some([200, 30, 40, 255].repeat(64)))
                .is_some()
        );
        let two = track("two", start);
        covers.step(Some(&two), at(2), || None);
        for secs in [3, 5] {
            assert!(covers.step(Some(&two), at(secs), || None).is_some());
        }
        assert_eq!(covers.step(Some(&two), at(10), || None), None);
    }
}
