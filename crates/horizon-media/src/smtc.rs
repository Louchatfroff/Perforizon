use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

use crate::{Command, NowPlaying};

const FILETIME_UNIX_EPOCH: i64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;

#[derive(Default)]
pub struct Player {
    manager: Option<Manager>,
    start_ticks: i64,
}

impl Player {
    fn session(&mut self) -> windows::core::Result<Session> {
        if self.manager.is_none() {
            self.manager = Some(Manager::RequestAsync()?.join()?);
        }
        self.manager.as_ref().map_or_else(
            || Err(windows::core::Error::empty()),
            Manager::GetCurrentSession,
        )
    }

    pub fn poll(&mut self) -> Option<NowPlaying> {
        self.read().ok().filter(|t| !t.title.is_empty())
    }

    fn read(&mut self) -> windows::core::Result<NowPlaying> {
        let session = self.session()?;
        let media = session.TryGetMediaPropertiesAsync()?.join()?;
        let info = session.GetPlaybackInfo()?;
        let timeline = session.GetTimelineProperties()?;
        let start = timeline.StartTime()?.Duration;
        self.start_ticks = start;
        let playing = info.PlaybackStatus()? == Status::Playing;
        let updated = timeline.LastUpdatedTime()?.UniversalTime;
        let age = if updated > FILETIME_UNIX_EPOCH {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .saturating_sub(ticks(updated - FILETIME_UNIX_EPOCH))
        } else {
            Duration::ZERO
        };
        let now = Instant::now();
        Ok(NowPlaying {
            title: media.Title()?.to_string(),
            artist: media.Artist()?.to_string(),
            playing,
            duration: ticks(timeline.EndTime()?.Duration.saturating_sub(start)),
            position: ticks(timeline.Position()?.Duration.saturating_sub(start)),
            at: now.checked_sub(age).unwrap_or(now),
            rate: info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0),
            lyrics: Default::default(),
        })
    }

    pub fn command(&mut self, command: Command) {
        let start = self.start_ticks;
        let done = self.session().and_then(|s| {
            match command {
                Command::Play => s.TryPlayAsync(),
                Command::Pause => s.TryPauseAsync(),
                Command::Next => s.TrySkipNextAsync(),
                Command::Seek(to) => {
                    let to = (to.as_secs_f64() * TICKS_PER_SECOND as f64) as i64;
                    s.TryChangePlaybackPositionAsync(start.saturating_add(to))
                }
            }?
            .join()
        });
        if !matches!(done, Ok(true)) {
            log::debug!("media: the player refused {command:?}");
        }
    }
}

fn ticks(ticks: i64) -> Duration {
    Duration::from_nanos((ticks.max(0) as u64).saturating_mul(100))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the media session of this computer"]
    fn reads_the_session() {
        let mut player = Player::default();
        match player.read() {
            Ok(t) => println!(
                "session: playing={} position={:?} duration={:?}",
                t.playing,
                t.position_at(Instant::now()),
                t.duration
            ),
            Err(e) => println!("no session: {:?}", e.code()),
        }
        assert!(player.manager.is_some());
    }
}
