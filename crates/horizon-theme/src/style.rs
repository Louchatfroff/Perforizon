use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::cover::Swatch;
use crate::glass::{from_oklch, luminance, oklch, ON_LIGHT};
use crate::night::over;
use crate::{contrast, Motion};



pub const TEXT_CONTRAST: f32 = 4.5;
pub const CONTROL_CONTRAST: f32 = 3.;
const INK_CONTRAST: f32 = 6.;

pub const FADE: Motion = Motion {
    name: "album",
    ms: 900,
    curve: [0.4, 0., 0.2, 1.],
};
pub const FADE_STEP: Duration = Duration::from_millis(33);
pub const DRIFT_TURN: Duration = Duration::from_secs(180);
pub const DRIFT_STEP: Duration = Duration::from_millis(250);
const DRIFT_CHROMA: f32 = 0.08;



#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Style {
    #[default]
    Current,
    Liquid,
    Frosted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Colours {
    #[default]
    Fixed,
    Changing,
    Album,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub blur: f32,
    pub veil: f32,
    pub rim_width: f32,
    pub rim: f32,
    pub specular: f32,
    pub refraction: f32,
    pub refraction_edge: f32,
    pub grain: f32,
    pub shadow_blur: f32,
    pub shadow_y: f32,
    pub shadow: f32,
}

pub const LIQUID: Pane = Pane {
    blur: 6.,
    veil: 0.36,
    rim_width: 1.,
    rim: 0.55,
    specular: 0.3,
    refraction: 10.,
    refraction_edge: 18.,
    grain: 0.,
    shadow_blur: 36.,
    shadow_y: 12.,
    shadow: 0.38,
};

pub const FROSTED: Pane = Pane {
    blur: 32.,
    veil: 0.72,
    rim_width: 1.,
    rim: 0.14,
    specular: 0.,
    refraction: 0.,
    refraction_edge: 0.,
    grain: 0.03,
    shadow_blur: 24.,
    shadow_y: 8.,
    shadow: 0.24,
};

impl Style {
    pub const ALL: [Self; 3] = [Self::Current, Self::Liquid, Self::Frosted];

    pub fn name(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Liquid => "liquid",
            Self::Frosted => "frosted",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn pane(self) -> Option<&'static Pane> {
        match self {
            Self::Current => None,
            Self::Liquid => Some(&LIQUID),
            Self::Frosted => Some(&FROSTED),
        }
    }
}

impl Colours {
    pub const ALL: [Self; 3] = [Self::Fixed, Self::Changing, Self::Album];

    pub fn name(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Changing => "changing",
            Self::Album => "album",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }
}



pub fn readable(colour: u32, under: u32, ratio: f32) -> u32 {
    let lighter = contrast(0xffffff, under) >= contrast(0x000000, under);
    let reads = |c: u32| {
        contrast(c, under) >= ratio && (luminance(c) > luminance(under)) == lighter
    };
    if reads(colour) {
        return colour;
    }
    let [mut near, chroma, hue] = oklch(colour);
    let (mut far, mut best) = if lighter {
        (1., 0xffffff)
    } else {
        (0., 0x000000)
    };
    for _ in 0..10 {
        let l = (near + far) / 2.;
        let c = from_oklch([l, chroma, hue]);
        if reads(c) {
            (far, best) = (l, c);
        } else {
            near = l;
        }
    }
    best
}

pub fn label_on(fill: u32) -> u32 {
    let best = if contrast(ON_LIGHT, fill) > contrast(0xffffff, fill) {
        ON_LIGHT
    } else {
        0xffffff
    };
    if contrast(best, fill) >= TEXT_CONTRAST {
        best
    } else {
        0x000000
    }
}



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scheme {
    pub accent: u32,
    pub accent_text: u32,
    pub on_accent: u32,
    pub veil: u32,
    pub veil_alpha: f32,
    pub drawn: u32,
    pub background: u32,
    pub ink: u32,
    pub muted: u32,
}

impl Scheme {
    pub fn new(swatch: Swatch, veil_alpha: f32, dark: bool, backdrop: u32) -> Self {
        let tone = |colour: u32, lightness: f32, most: f32| {
            let [_, chroma, hue] = oklch(colour);
            from_oklch([lightness, chroma.min(most), hue])
        };
        let (veil, background, ink, muted) = if dark {
            (
                tone(swatch.tint, 0.2, 0.045),
                tone(swatch.background, 0.15, 0.04),
                0xffffff,
                0xa9adba,
            )
        } else {
            (
                tone(swatch.tint, 0.96, 0.02),
                tone(swatch.background, 0.93, 0.03),
                0x16181f,
                0x5a5e6b,
            )
        };



        let first = (veil_alpha.clamp(0., 1.) * 100.).round() as u32;
        let veil_alpha = (first..100)
            .map(|a| a as f32 / 100.)
            .find(|&a| contrast(ink, over(veil, a, backdrop)) >= INK_CONTRAST)
            .unwrap_or(1.);
        let drawn = over(veil, veil_alpha, backdrop);



        let accent = readable(swatch.accent, drawn, CONTROL_CONTRAST);
        Self {
            accent,
            accent_text: readable(swatch.accent, drawn, TEXT_CONTRAST),
            on_accent: label_on(accent),
            veil,
            veil_alpha,
            drawn,
            background,
            ink,
            muted: readable(muted, drawn, TEXT_CONTRAST),
        }
    }
}



pub fn drift(accent: u32, elapsed: Duration) -> u32 {
    let turn = DRIFT_TURN.as_millis();
    let part = (elapsed.as_millis() % turn) as f32 / turn as f32;
    if part == 0. {
        return accent;
    }
    let [l, chroma, hue] = oklch(accent);
    from_oklch([
        l,
        chroma.max(DRIFT_CHROMA),
        hue + part * std::f32::consts::TAU,
    ])
}



static ALBUM: Mutex<Option<Swatch>> = Mutex::new(None);
static ALBUM_WANTED: AtomicBool = AtomicBool::new(false);

fn lock_album() -> MutexGuard<'static, Option<Swatch>> {
    ALBUM.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn album() -> Option<Swatch> {
    *lock_album()
}

pub fn set_album(swatch: Option<Swatch>) {
    *lock_album() = swatch;
}

pub fn album_wanted() -> bool {
    ALBUM_WANTED.load(Ordering::Relaxed)
}

pub fn set_album_wanted(on: bool) {
    ALBUM_WANTED.store(on, Ordering::Relaxed);
}



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub swatch: Swatch,
    pub next: Option<Duration>,
}

#[derive(Clone, Copy, Debug)]
pub struct Live {
    colours: Colours,
    from: Swatch,
    to: Swatch,
    since: Option<Instant>,
    origin: Instant,
}

impl Live {
    pub fn new(accent: u32, now: Instant) -> Self {
        let swatch = Swatch::of(accent);
        Self {
            colours: Colours::Fixed,
            from: swatch,
            to: swatch,
            since: None,
            origin: now,
        }
    }

    pub fn frame(&mut self, colours: Colours, accent: u32, now: Instant, still: bool) -> Frame {
        self.advance(colours, accent, album(), now, still)
    }

    fn shown(&self, now: Instant) -> Swatch {
        match self.since {
            Some(since) => {
                let part = now.saturating_duration_since(since).as_secs_f32() / FADE.secs();
                self.from.fade(self.to, FADE.ease(part))
            }
            None => self.to,
        }
    }

    fn advance(
        &mut self,
        colours: Colours,
        accent: u32,
        album: Option<Swatch>,
        now: Instant,
        still: bool,
    ) -> Frame {
        let switched = self.colours != colours;
        if switched {
            self.origin = now;
        }
        let drifting = colours == Colours::Changing && !still;
        let target = match colours {
            Colours::Changing if drifting => {
                Swatch::of(drift(accent, now.saturating_duration_since(self.origin)))
            }
            Colours::Album => album.unwrap_or(Swatch::of(accent)),
            _ => Swatch::of(accent),
        };



        if still || colours == Colours::Fixed {
            self.since = None;
        } else if switched || (!drifting && target != self.to) {
            self.from = self.shown(now);
            self.since = Some(now);
        }
        self.colours = colours;
        self.to = target;
        if self
            .since
            .is_some_and(|since| now.saturating_duration_since(since) >= FADE.duration())
        {
            self.since = None;
        }
        Frame {
            swatch: self.shown(now),
            next: if self.since.is_some() {
                Some(FADE_STEP)
            } else {
                drifting.then_some(DRIFT_STEP)
            },
        }
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_names_round_trip() {
        for style in Style::ALL {
            assert_eq!(Style::parse(style.name()), Some(style));
        }
        for colours in Colours::ALL {
            assert_eq!(Colours::parse(colours.name()), Some(colours));
        }
        assert_eq!(Style::parse("other"), None);
        assert!(Style::default().pane().is_none());
    }



    #[test]
    fn every_scheme_reads_over_any_backdrop() {
        for step in 0..36 {
            let hue = (step as f32 * 10.).to_radians();
            for lightness in [0.05, 0.35, 0.65, 0.95] {
                let swatch = Swatch::of(from_oklch([lightness, 0.2, hue]));
                for dark in [true, false] {
                    let worst = if dark { 0xffffff } else { 0x000000 };
                    for pane in [LIQUID, FROSTED] {
                        let s = Scheme::new(swatch, pane.veil, dark, worst);
                        assert!(contrast(s.on_accent, s.accent) >= TEXT_CONTRAST);
                        for backdrop in [0x000000, 0x808080, 0xffffff] {
                            let drawn = over(s.veil, s.veil_alpha, backdrop);
                            for text in [s.ink, s.muted, s.accent_text] {
                                assert!(
                                    contrast(text, drawn) >= TEXT_CONTRAST,
                                    "{text:06x} on {drawn:06x}"
                                );
                            }
                            assert!(contrast(s.accent, drawn) >= CONTROL_CONTRAST);
                        }
                    }
                }
            }
        }
    }



    #[test]
    fn the_drift_starts_at_the_accent_and_closes_its_turn() {
        assert_eq!(drift(0x6b4bff, Duration::ZERO), 0x6b4bff);
        assert_eq!(drift(0x6b4bff, DRIFT_TURN), 0x6b4bff);
        assert_ne!(drift(0x6b4bff, DRIFT_TURN / 3), 0x6b4bff);
        assert_ne!(drift(0x808080, DRIFT_TURN / 3), 0x808080);
    }



    #[test]
    fn a_new_cover_fades_once_and_reduced_motion_jumps() {
        let start = Instant::now();
        let accent = 0x6b4bff;
        let cover = Swatch::of(0xe07020);
        let mut live = Live::new(accent, start);
        let fixed = live.advance(Colours::Fixed, accent, Some(cover), start, false);
        assert_eq!((fixed.swatch, fixed.next), (Swatch::of(accent), None));

        let first = live.advance(Colours::Album, accent, Some(cover), start, false);
        assert_eq!(first.swatch, Swatch::of(accent));
        assert_eq!(first.next, Some(FADE_STEP));
        let half = start + FADE.duration() / 2;
        let middle = live.advance(Colours::Album, accent, Some(cover), half, false);
        assert!(middle.swatch != cover && middle.swatch != Swatch::of(accent));
        let end = start + FADE.duration();
        let last = live.advance(Colours::Album, accent, Some(cover), end, false);
        assert_eq!((last.swatch, last.next), (cover, None));

        let jumped = live.advance(Colours::Album, accent, None, end, true);
        assert_eq!((jumped.swatch, jumped.next), (Swatch::of(accent), None));
    }
}
