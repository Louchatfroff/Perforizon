use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use horizon_theme::cover::Swatch;
use horizon_theme::night::over;
use horizon_theme::style::{
    Colours, Live, Pane, Scheme, Style, TEXT_CONTRAST, label_on, readable, set_album_wanted,
};
use horizon_theme::contrast;

use super::{card, fill, hex, ring};
use crate::hud::{Blend, HudAtlas, HudBatch, HudVertex};
use crate::menu_style::{self, OverlayColours, SettingsColours};



const GLARE: u32 = 0x737373;
const GREY: u32 = 0xa0a0a0;
const LIT: f32 = 41. / 255.;
const FACE_CONTRAST: f32 = 5.5;
const AGAIN: Duration = Duration::from_millis(250);
const SEATS: usize = 4;
pub(super) const WIDGET_CORNER: f32 = 4.;
const PANEL_CORNER: f32 = 5.;



#[derive(Clone, Copy, Debug)]
struct Look {
    settings: SettingsColours,
    overlay: OverlayColours,
    pane: Option<&'static Pane>,
    strength: f32,
    veil: u32,
    thin: u8,
    dense: u8,
    flat: u8,
    screen: bool,
}

#[derive(Clone, Copy)]
struct Seat {
    chosen: (Style, Colours),
    live: Live,
    swatch: Swatch,
    due: Instant,
    look: Look,
}

thread_local! {
    static LOOK: Cell<Option<Look>> = const { Cell::new(None) };
    static LIVE: RefCell<[Option<Seat>; SEATS]> = const { RefCell::new([None; SEATS]) };
}



pub fn set_theme((style, colours): (Style, Colours), screen: bool) {
    let seat = horizon_hooks::seat().min(SEATS - 1);
    LIVE.with_borrow_mut(|seats| {
        if (style, colours) == (Style::Current, Colours::Fixed) {
            LOOK.set(None);
            if seats[seat].take().is_some() {
                want_album(seats);
            }
            return;
        }
        let now = Instant::now();
        let accent = menu_style::get().settings.accent;
        let before = seats[seat];
        let chosen = (style, colours);
        if let Some(mut kept) = before.filter(|s| s.chosen == chosen && now < s.due) {
            kept.look.screen = screen;
            LOOK.set(Some(kept.look));
            return;
        }



        let mut live = before.map_or_else(|| Live::new(accent, now), |s| s.live);
        let still = horizon_threads::reduced_motion::reduced_motion();
        let frame = live.frame(colours, accent, now, still);
        let mut look = before
            .filter(|s| s.chosen == chosen && s.swatch == frame.swatch)
            .map_or_else(|| look(style, colours, frame.swatch), |s| s.look);
        look.screen = screen;
        seats[seat] = Some(Seat {
            chosen,
            live,
            swatch: frame.swatch,
            due: now + frame.next.unwrap_or(AGAIN).min(AGAIN),
            look,
        });
        LOOK.set(Some(look));
        if before.is_none_or(|s| s.chosen != chosen) {
            want_album(seats);
        }
    });
}

fn want_album(seats: &[Option<Seat>; SEATS]) {
    let wanted = |s: &Seat| s.chosen.1 == Colours::Album;
    set_album_wanted(seats.iter().flatten().any(wanted));
}



fn reads_from(veil: u32, first: f32, under: u32) -> f32 {
    ((first * 100.).round() as u32..100)
        .map(|a| a as f32 / 100.)
        .find(|&a| contrast(GREY, over(veil, a, under)) >= TEXT_CONTRAST)
        .unwrap_or(1.)
}

fn byte(part: f32) -> u8 {
    (part * 255.).ceil() as u8
}

fn look(style: Style, colours: Colours, swatch: Swatch) -> Look {
    let base = menu_style::get();
    let pane = style.pane();
    let scheme = Scheme::new(swatch, pane.map_or(1., |p| p.veil), true, GLARE);
    let dense = reads_from(scheme.veil, scheme.veil_alpha, GLARE);
    let flat = reads_from(scheme.veil, scheme.veil_alpha, 0xffffff);
    let mut settings = base.settings;
    let mut overlay = base.overlay;



    let drawn = match pane {
        Some(_) => {
            let solid = over(scheme.veil, flat, 0xffffff);
            let lightest = if contrast(0xffffff, scheme.drawn) < contrast(0xffffff, solid) {
                scheme.drawn
            } else {
                solid
            };
            over(scheme.ink, LIT, lightest)
        }
        None => over(settings.page, f32::from(card::ALPHA) / 255., 0xffffff),
    };
    let reads = |colour: u32| readable(colour, drawn, TEXT_CONTRAST);
    if pane.is_some() {
        settings.page = scheme.veil;
        settings.ink = scheme.ink;
        settings.ink_soft = reads(settings.ink_soft);
        settings.muted = reads(settings.muted);
        settings.success = reads(settings.success);
        settings.warn = reads(settings.warn);
        settings.danger = reads(settings.danger);
        settings.accent = reads(settings.accent);
        overlay.page = scheme.veil;
    }
    if colours != Colours::Fixed {
        settings.accent = reads(swatch.accent);
        settings.face = readable(swatch.accent, 0xffffff, FACE_CONTRAST);
        settings.face_hover = readable(swatch.accent, 0xffffff, TEXT_CONTRAST);
        overlay.accent = settings.accent;
        overlay.on_accent = label_on(settings.accent);
        overlay.lit = settings.face;
        overlay.lit_edge = settings.accent;
    }
    Look {
        settings,
        overlay,
        pane,
        strength: if style == Style::Liquid {
            f32::INFINITY
        } else {
            f32::NEG_INFINITY
        },
        veil: scheme.veil,
        thin: byte(scheme.veil_alpha),
        dense: byte(dense),
        flat: byte(flat),
        screen: false,
    }
}



pub(super) fn settings() -> SettingsColours {
    LOOK.get()
        .map_or_else(|| menu_style::get().settings, |look| look.settings)
}

pub fn overlay() -> OverlayColours {
    LOOK.get()
        .map_or_else(|| menu_style::get().overlay, |look| look.overlay)
}

fn glazed() -> Option<(Look, &'static Pane)> {
    let look = LOOK.get()?;
    Some((look, look.pane?))
}

pub(super) fn backing() -> Option<u32> {
    glazed().map(|(look, _)| hex(look.veil, look.flat))
}

pub(crate) fn pack_keeps(atlas: &HudAtlas, sprite: &str) -> bool {
    !atlas.restyled.is_empty() && glazed().is_some() && atlas.restyled.contains(sprite)
}



#[derive(Clone, Copy)]
pub(super) enum Fill {
    Thin,
    Dense,
    Solid(u32),
}

#[derive(Clone, Copy)]
pub(super) struct Sheet {
    pub fill: Fill,
    pub light: u8,
    pub rim: u32,
    pub lit: bool,
    pub corner: f32,
    pub shadow: bool,
    pub fade: u8,
}

impl Sheet {
    fn plain(fill: Fill, corner: f32) -> Self {
        Self {
            fill,
            light: 0,
            rim: 0xffffff,
            lit: false,
            corner,
            shadow: false,
            fade: 255,
        }
    }
}

pub(super) fn sheet(batch: &mut HudBatch, rect: [f32; 4], sheet: Sheet) -> bool {
    let Some((look, pane)) = glazed().filter(|(look, _)| look.screen) else {
        return false;
    };
    let [x, y, w, h] = rect;
    if !(w > 0. && h > 0.) {
        return true;
    }
    let (veil, alpha) = match sheet.fill {
        Fill::Thin => (look.veil, look.thin),
        Fill::Dense => (look.veil, look.dense),
        Fill::Solid(colour) => (colour, 255),
    };
    let veil = over(look.settings.ink, f32::from(sheet.light) / 255., veil);
    let half = [w / 2., h / 2.];
    let corner = sheet.corner.min(half[0]).min(half[1]).max(0.01);
    let reach = if sheet.shadow {
        (pane.shadow_blur + pane.shadow_y) / 2.
    } else {
        0.
    };
    let start = batch.vertices.len();
    for [sx, sy] in [
        [-1., -1.],
        [1., -1.],
        [1., 1.],
        [-1., -1.],
        [1., 1.],
        [-1., 1.],
    ] {
        let offset = [sx * (half[0] + reach), sy * (half[1] + reach)];
        batch.vertices.push(HudVertex {
            pos: [x + half[0] + offset[0], y + half[1] + offset[1]],
            uv: offset,
            color: hex(veil, card::faded_alpha(alpha, sheet.fade)),
            depth: if sheet.lit { -corner } else { corner },
            glint_uv: [half[0], if sheet.shadow { -half[1] } else { half[1] }],
            cit_tint: hex(sheet.rim, alpha),
            text: 0,
        });
    }
    batch.blend_since(start, Blend::Region(look.strength.to_bits()));
    true
}

pub(super) fn panel(batch: &mut HudBatch, rect: [f32; 4]) -> bool {
    let plain = Sheet::plain(Fill::Thin, PANEL_CORNER);
    sheet(
        batch,
        rect,
        Sheet {
            shadow: true,
            ..plain
        },
    )
}

pub(crate) fn list(batch: &mut HudBatch, rect: [f32; 4]) -> bool {
    sheet(batch, rect, Sheet::plain(Fill::Dense, 0.))
}



pub fn plate(batch: &mut HudBatch, atlas: &HudAtlas, rect: [f32; 4], argb: u32) {
    let alpha = (argb >> 24) as u8;
    let Some(look) = LOOK.get().filter(|_| alpha > 0) else {
        return fill(batch, atlas, rect, hex(argb & 0xff_ffff, alpha));
    };
    match look.pane {
        Some(pane) => {
            fill(batch, atlas, rect, hex(look.veil, alpha.max(look.flat)));
            ring(
                batch,
                atlas,
                rect,
                hex(look.settings.ink, byte(pane.rim / 2.)),
            );
        }
        None => fill(batch, atlas, rect, hex(look.veil, alpha)),
    }
}

pub fn toast(batch: &mut HudBatch, atlas: &HudAtlas, sprite: &str, rect: [f32; 4]) -> bool {
    let Some((look, _)) = glazed().filter(|_| card::cards()) else {
        return false;
    };
    if pack_keeps(atlas, sprite) {
        return false;
    }
    plate(batch, atlas, rect, u32::from(look.flat) << 24);
    true
}



#[cfg(test)]
mod tests {
    use super::*;

    const ACCENTS: [u32; 7] = [
        0x9a86ff, 0xffffff, 0x000000, 0xffe600, 0xff0000, 0x00ff66, 0x0000ff,
    ];

    #[test]
    fn every_look_keeps_its_text_readable() {
        for style in Style::ALL {
            for colours in Colours::ALL {
                for accent in ACCENTS {
                    let look = look(style, colours, Swatch::of(accent));
                    let s = look.settings;
                    let at = |alpha: u8, under| over(s.page, f32::from(alpha) / 255., under);
                    let (sheets, name) = match look.pane {
                        Some(_) => (vec![at(look.thin, GLARE), at(look.flat, 0xffffff)], "glass"),
                        None => (vec![at(card::ALPHA, 0xffffff)], "cards"),
                    };
                    for sheet in sheets {
                        for text in [0xffffff, s.ink_soft, s.muted, s.accent] {
                            let got = contrast(text, sheet);
                            assert!(got >= 4.4, "{style:?} {colours:?} {name} {text:06x}: {got}");
                        }
                    }
                    if look.pane.is_some() {
                        assert!(contrast(GREY, at(look.dense, GLARE)) >= 4.4);
                        assert!(contrast(GREY, at(look.flat, 0xffffff)) >= 4.4);
                    }
                    if colours != Colours::Fixed {
                        assert!(contrast(0xffffff, s.face) >= 4.5);
                        assert!(contrast(0xffffff, s.face_hover) >= 4.5);
                    }
                }
            }
        }
    }

    #[test]
    fn the_current_style_with_fixed_colours_changes_nothing() {
        set_theme((Style::Current, Colours::Fixed), true);
        assert_eq!(settings(), menu_style::get().settings);
        assert_eq!(overlay(), menu_style::get().overlay);
        let mut batch = HudBatch::scratch([320, 240]);
        assert!(!panel(&mut batch, [10., 10., 100., 40.]));
        assert!(batch.vertices.is_empty() && backing().is_none());
    }

    #[test]
    fn glass_is_only_for_open_screens() {
        let atlas = crate::hud::test_atlas();
        let mut batch = HudBatch::scratch([320, 240]);
        set_theme((Style::Liquid, Colours::Fixed), false);
        assert!(!panel(&mut batch, [10., 10., 100., 40.]));
        plate(&mut batch, &atlas, [0., 0., 40., 10.], 0x7800_0000);
        assert!(batch.blur_regions(0..u32::MAX).next().is_none());
        set_theme((Style::Liquid, Colours::Fixed), true);
        assert!(panel(&mut batch, [10., 10., 100., 40.]));
        assert_eq!(batch.blur_regions(0..u32::MAX).count(), 1);
        set_theme((Style::Current, Colours::Fixed), true);
    }
}
