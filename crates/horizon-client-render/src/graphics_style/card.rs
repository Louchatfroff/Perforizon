use super::theme::{self, Fill, Sheet, WIDGET_CORNER, pack_keeps};
use super::{WHITE, accent, b, face, face_hover, fill, hex, muted, ring};
use crate::hud::{HudAtlas, HudBatch};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const ALPHA: u8 = 235;

static ON: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static PINNED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn set_cards(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn cards() -> bool {
    #[cfg(test)]
    if PINNED.get() {
        return true;
    }
    ON.load(Ordering::Relaxed)
}

#[cfg(test)]
pub(crate) fn with_cards<R>(f: impl FnOnce() -> R) -> R {
    let before = PINNED.replace(true);
    let out = f();
    PINNED.set(before);
    out
}

pub(super) fn faded_alpha(alpha: u8, by: u8) -> u8 {
    (u32::from(alpha) * u32::from(by) / 255) as u8
}

fn faded(colour: u32, tint: u32) -> u32 {
    let alpha = (colour >> 24) * (tint >> 24) / 255;
    alpha << 24 | colour & 0xff_ffff
}

fn raised(page: u32, ink: u32, alpha: u32) -> u32 {
    let mix = |shift: u32| {
        let part = |colour: u32| colour >> shift & 0xff;
        ((part(page) * (255 - alpha) + part(ink) * alpha) / 255) << shift
    };
    hex(mix(0) | mix(8) | mix(16), 255)
}

const SELECTED: u32 = 24;
const HOVERED: u32 = 14;

pub fn row_card(selected: bool) -> [u32; 2] {
    let (page, ink) = (b().page, b().ink);
    if selected {
        [accent(), raised(page, ink, SELECTED)]
    } else {
        [raised(page, ink, 60), raised(page, ink, HOVERED)]
    }
}

pub fn row_box(selected: bool, hovered: bool) -> Option<[u32; 2]> {
    if cards() {
        return (selected || hovered).then(|| row_card(selected));
    }
    selected.then_some([WHITE, hex(0, 255)])
}

pub fn row_grey() -> u32 {
    if cards() { muted() } else { hex(0x808080, 255) }
}

pub fn row_red() -> u32 {
    if cards() { 0xff5555 } else { 0xff0000 }
}

pub fn main_action(batch: &mut HudBatch, atlas: &HudAtlas, rect: [f32; 4], lit: bool) {
    if !cards() || pack_keeps(atlas, "gui/sprites/widget/button") {
        return;
    }
    let glass = Sheet {
        fill: Fill::Solid(if lit { b().face_hover } else { b().face }),
        light: 0,
        rim: 0xffffff,
        lit,
        corner: WIDGET_CORNER,
        shadow: false,
        fade: 255,
    };
    if theme::sheet(batch, rect, glass) {
        return;
    }
    fill(batch, atlas, rect, if lit { face_hover() } else { face() });
    if lit {
        ring(batch, atlas, rect, WHITE);
    }
}

pub(crate) fn sprite(
    batch: &mut HudBatch,
    atlas: &HudAtlas,
    name: &str,
    rect: [f32; 4],
    tint: u32,
) -> bool {
    if !cards() || pack_keeps(atlas, name) {
        return false;
    }
    let Some(widget) = name.strip_prefix("gui/sprites/widget/") else {
        return false;
    };
    let quiet = hex(b().ink, 60);
    let (page, light, edge) = match widget {
        "button" | "slider" | "tab" => (b().page, 0, quiet),
        "button_highlighted" | "slider_highlighted" | "tab_highlighted" => (b().page, 30, accent()),
        "tab_selected" | "tab_selected_highlighted" => (b().page, 30, accent()),
        "button_disabled" => (b().page, 0, hex(b().ink, 26)),
        "slider_handle" => (b().page, 60, hex(b().ink_soft, 255)),
        "slider_handle_highlighted" => (b().page, 60, accent()),
        "text_field" => (b().outline, 0, quiet),
        "text_field_highlighted" => (b().outline, 0, accent()),
        "scroller_background" => (b().page, 0, 0),
        "scroller" => (b().page, 90, 0),
        _ => return false,
    };
    if !widget.starts_with("scroller") && !widget.starts_with("slider_handle") {
        let lit = widget.ends_with("_highlighted") || widget == "tab_selected";
        let glass = Sheet {
            fill: if widget.starts_with("text_field") {
                Fill::Dense
            } else {
                Fill::Thin
            },
            light,
            rim: match widget {
                "button_disabled" => b().page,
                _ if lit => b().accent,
                _ => b().ink,
            },
            lit,
            corner: WIDGET_CORNER,
            shadow: false,
            fade: (tint >> 24) as u8,
        };
        if theme::sheet(batch, rect, glass) {
            return true;
        }
    }
    fill(batch, atlas, rect, faded(hex(page, ALPHA), tint));
    if light > 0 {
        fill(batch, atlas, rect, faded(hex(b().ink, light), tint));
    }
    if edge != 0 {
        ring(batch, atlas, rect, faded(edge, tint));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{menu_style, ui};

    fn channels(colour: u32) -> [f32; 4] {
        [0, 8, 16, 24].map(|shift| (colour >> shift & 0xff) as f32 / 255.0)
    }

    fn over(top: u32, under: [f32; 3]) -> [f32; 3] {
        let [r, g, b, a] = channels(top);
        let mix = |c: f32, u: f32| c * a + u * (1.0 - a);
        [mix(r, under[0]), mix(g, under[1]), mix(b, under[2])]
    }

    fn luminance(c: [f32; 3]) -> f32 {
        let l = c.map(|c| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
    }

    fn contrast(text: u32, under: [f32; 3]) -> f32 {
        let [r, g, b, _] = channels(text);
        let (a, b) = (luminance([r, g, b]), luminance(under));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn card_text_is_readable_over_white_and_black() {
        let neutral = menu_style::NEUTRAL.settings;
        let blocks = horizon_theme::BLOCKS_DARK;
        let grey = 0xa0a0a0;
        for (page, ink, soft, muted) in [
            (neutral.page, neutral.ink, neutral.ink_soft, neutral.muted),
            (blocks.page, blocks.ink, blocks.ink_soft, blocks.muted),
        ] {
            for behind in [[0.0; 3], [1.0; 3]] {
                let card = over(hex(page, ALPHA), behind);
                let lit = over(hex(ink, 60), card);
                for text in [0xffffff, soft, muted, grey] {
                    let got = contrast(hex(text, 255), card);
                    assert!(got >= 4.5, "{text:06x} on {page:06x}: {got}");
                }
                assert!(contrast(u32::MAX, lit) >= 4.5);
            }
            for row in [SELECTED, HOVERED] {
                let row = over(raised(page, ink, row), [0.0; 3]);
                for text in [0xffffff, muted, 0xff5555] {
                    let got = contrast(hex(text, 255), row);
                    assert!(got >= 4.5, "{text:06x} on a row of {page:06x}: {got}");
                }
            }
        }
        for face in [neutral.face, neutral.face_hover, blocks.face, 0x6a50e6] {
            assert!(contrast(u32::MAX, over(hex(face, 255), [0.0; 3])) >= 4.5);
        }
    }

    #[test]
    fn list_rows_keep_the_vanilla_box_until_cards_are_on() {
        assert_eq!(row_box(true, true), Some([u32::MAX, 0xff00_0000]));
        assert_eq!(row_box(false, true), None);
        assert_eq!((row_grey(), row_red()), (0xff80_8080, 0xff0000));
        with_cards(|| {
            assert_eq!(row_box(true, false), Some(row_card(true)));
            assert_eq!(row_box(false, true), Some(row_card(false)));
            assert_ne!(row_card(true), row_card(false));
            assert_eq!(row_box(false, false), None);
        });
    }

    #[test]
    fn widgets_draw_flat_only_while_cards_are_on() {
        let source = crate::resource_source::ResourceSource::indexed(Default::default());
        let atlas = HudAtlas::build(&source).unwrap();
        let draw = |name: &str| {
            let mut batch = HudBatch::scratch([320, 240]);
            let drawn = sprite(
                &mut batch,
                &atlas,
                name,
                [10.0, 10.0, 200.0, 20.0],
                u32::MAX,
            );
            (drawn, batch.vertices.len())
        };
        assert_eq!(draw("gui/sprites/widget/button"), (false, 0));
        with_cards(|| {
            assert!(draw("gui/sprites/widget/button").0);
            assert_eq!(draw("gui/sprites/icon/language"), (false, 0));
            let mut batch = HudBatch::scratch([320, 240]);
            let rect = [10.0, 10.0, 200.0, 20.0];
            ui::nine_slice(
                &mut batch,
                &atlas,
                "gui/sprites/widget/button",
                rect[0],
                rect[1],
                rect[2],
                rect[3],
                u32::MAX,
            );
            for v in &batch.vertices {
                assert!((rect[0]..=rect[0] + rect[2]).contains(&v.pos[0]));
                assert!((rect[1]..=rect[1] + rect[3]).contains(&v.pos[1]));
            }
        });
    }
}
