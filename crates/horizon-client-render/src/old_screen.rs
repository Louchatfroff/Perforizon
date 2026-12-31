// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2024-2027 lowercasebtw
// Copyright (C) 2024-2027 mixces
// Copyright (C) 2024-2027 Contributors to the project retain their copyright
// https://github.com/Polyfrost/OverflowAnimationsV2 at 82141b6df19f876ba2103ea9fa63b068d44e1b8d
// Translated from ItemUtil.kt, MixinItem_DurabilityBarColor.java, MixinGuiGraphics_ToolTipItemBar.java,
// MixinSlotWidget.java, MixinAbstractButton_LegacyTextHoverColor.java,
// MixinAbstractSelectionList_ListGradientBackground.java, MixinTextureTransform_GlintSpeeds.java
// and MixinPlayerTabOverlay_TabListStyle.java

use crate::hud_layout::GuiDraw;
use std::sync::atomic::{AtomicU32, Ordering};

pub const TOOLTIP: u32 = 1;
pub const SLOT_HOVER: u32 = 2;
pub const BUTTON_TEXT: u32 = 4;
pub const LIST_EDGES: u32 = 8;
pub const F3_NO_BACK: u32 = 16;
pub const F3_SHADOW: u32 = 32;
pub const CHAT_PLACE: u32 = 64;
pub const DURABILITY: u32 = 128;
pub const RARITY: u32 = 256;
pub const ITEM_GLINT: u32 = 512;

static LOOKS: AtomicU32 = AtomicU32::new(0);

pub fn set(looks: u32) {
    LOOKS.store(looks, Ordering::Relaxed);
}

pub fn on(look: u32) -> bool {
    LOOKS.load(Ordering::Relaxed) & look != 0
}



pub fn durability_colour(damage: i32, max_damage: i32) -> u32 {
    let value = 255.0 - f64::from(damage) * 255.0 / f64::from(max_damage.max(1));
    let value = value.round().clamp(0.0, 255.0) as u32;
    (255 - value) << 16 | value << 8
}

pub fn durability_back(colour: u32) -> Option<u32> {
    let (red, green, blue) = (colour >> 16 & 255, colour >> 8 & 255, colour & 255);
    (on(DURABILITY) && blue == 0 && red + green == 255).then_some(0xFF00_4000 | (red / 4) << 16)
}



pub fn rarity(item: &str) -> Option<&'static str> {
    if !on(RARITY) {
        return None;
    }
    Some(match item.strip_prefix("minecraft:").unwrap_or(item) {
        "golden_apple" | "end_crystal" => "rare",
        "nether_star" | "elytra" | "dragon_head" => "uncommon",
        "enchanted_golden_apple" => "epic",
        "trident" => "common",
        _ => return None,
    })
}



pub fn button_text(active: bool, hovered: bool) -> Option<[u8; 3]> {
    on(BUTTON_TEXT).then_some(match (active, hovered) {
        (false, _) => [0xA0, 0xA0, 0xA0],
        (true, true) => [0xFF, 0xFF, 0xA0],
        (true, false) => [0xE0, 0xE0, 0xE0],
    })
}

pub fn chat_bottom() -> i32 {
    if on(CHAT_PLACE) { 28 } else { 40 }
}



pub fn glint_offsets(millis: f32, speed: f32) -> [f32; 2] {
    let ticks = (f64::from(millis) * f64::from(speed)) as i64;
    [
        (ticks % 4873) as f32 / 4873.0,
        (ticks % 3000) as f32 / 3000.0,
    ]
}



pub fn tab_columns(players: i32) -> (i32, i32, i32) {
    let (mut columns, mut rows) = (1, players);
    while rows > 20 {
        columns += 1;
        rows = (players + columns - 1) / columns;
    }
    (columns, rows, (300 / columns).min(150))
}

pub fn fill(x0: i32, y0: i32, x1: i32, y1: i32, color: u32) -> GuiDraw {
    GuiDraw::Fill {
        x0,
        y0,
        x1,
        y1,
        color,
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_bar_goes_from_green_to_red() {
        assert_eq!(durability_colour(0, 100), 0x00_FF00);
        assert_eq!(durability_colour(100, 100), 0xFF_0000);
        assert_eq!(durability_colour(1, 0), 0xFF_0000);
    }

    #[test]
    fn the_old_list_keeps_twenty_rows() {
        assert_eq!(tab_columns(20), (1, 20, 150));
        assert_eq!(tab_columns(21), (2, 11, 150));
        assert_eq!(tab_columns(80), (4, 20, 75));
    }
}
