use super::*;
use horizon_theme::cover::Swatch;
use horizon_theme::glass::oklab;
use horizon_theme::style::{self, Colours, Live};

const STEP: Duration = Duration::from_secs(1);
const SCENERY_STEP: f32 = 0.04;



pub(super) struct LiveColours {
    live: Live,
    clock: sky::Clock,
    epoch: Instant,
    asked: Option<(Colours, u32, bool)>,
    swatch: Option<Swatch>,
    fading: bool,
    scenery: Option<u32>,
    following: bool,
    wake: Option<gpui::Task<()>>,
}

impl Default for LiveColours {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            live: Live::new(0, now),
            clock: sky::Clock::default(),
            epoch: now,
            asked: None,
            swatch: None,
            fading: false,
            scenery: None,
            following: false,
            wake: None,
        }
    }
}

fn near(a: u32, b: u32) -> bool {
    let (a, b) = (oklab(a), oklab(b));
    let apart: f32 = (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum();
    apart < SCENERY_STEP * SCENERY_STEP
}

impl LiveColours {
    pub(super) fn swatch(&self) -> Option<Swatch> {
        self.swatch
    }

    pub(super) fn scenery(&mut self, accent: u32) -> u32 {
        if self.swatch.is_none() {
            return accent;
        }
        match self.scenery {
            Some(held) if self.fading || near(held, accent) => held,
            _ => {
                self.scenery = Some(accent);
                accent
            }
        }
    }
}



impl Launcher {
    pub(super) fn live_colours(&mut self, window: &Window, cx: &mut Context<Self>) {
        let colours = self.settings.colours();
        let active = window.is_window_active();
        let live = &mut self.colours;
        let follow = colours == Colours::Album && active;
        if live.following != follow {
            live.following = follow;
            horizon_media::covers::follow(follow);
        }
        if colours == Colours::Fixed {
            if live.swatch.is_some() {
                *live = LiveColours::default();
                self.restyle = true;
            }
            return;
        }



        sky::set_preference(self.settings.reduce_motion);
        let accent = self.settings.accent.rgb();
        let asked = (colours, accent, motion::still());
        let real = Instant::now();
        live.clock.set(active, real);
        let same = live.asked == Some(asked);
        if !active {
            live.wake = None;
            if same {
                return;
            }
        } else if same && live.wake.is_some() {
            return;
        }



        let now = live.epoch + live.clock.at(real);
        if live.swatch.is_none() {
            live.live = Live::new(accent, now);
        }
        let seen = style::album();
        let frame = live.live.frame(colours, accent, now, asked.2);
        live.asked = Some(asked);
        live.fading = frame.next == Some(style::FADE_STEP);
        if live.swatch != Some(frame.swatch) {
            live.swatch = Some(frame.swatch);
            self.restyle = true;
        }



        let waits = frame.next.is_none();
        live.wake = None;
        if !active || (waits && colours != Colours::Album) {
            return;
        }
        let after = if live.fading { style::FADE_STEP } else { STEP };
        live.wake = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(after).await;
                if !waits || style::album() != seen {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.colours.wake = None;
                cx.notify();
            });
        }));
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scenery_waits_for_a_fade_and_skips_small_steps() {
        let mut live = LiveColours::default();
        assert_eq!(live.scenery(0x112233), 0x112233);
        live.swatch = Some(Swatch::of(0x6b4bff));
        assert_eq!(live.scenery(0x6b4bff), 0x6b4bff);
        assert_eq!(live.scenery(0x6c4cfe), 0x6b4bff);
        live.fading = true;
        assert_eq!(live.scenery(0xe07020), 0x6b4bff);
        live.fading = false;
        assert_eq!(live.scenery(0xe07020), 0xe07020);
    }
}
