// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2024-2027 lowercasebtw
// Copyright (C) 2024-2027 mixces
// Copyright (C) 2024-2027 Contributors to the project retain their copyright
// https://github.com/Polyfrost/OverflowAnimationsV2 at 82141b6df19f876ba2103ea9fa63b068d44e1b8d
// Translated from ItemUtil.kt, FirstPersonUtil.kt, TransformUtil.kt,
// MixinFirstPersonHandsAndItemsRenderer_FirstPersonItemPositions.java,
// MixinItemInHandLayer_ThirdPersonItemPositions.java and MixinItemStackRenderLayerState.java

use crate::first_person::{ItemPose, is_modern_flat_display, item_pose};
use crate::item_render::ItemRenderState;
use crate::pvp::{Held, Moved, Places};
use glam::{Mat4, Vec3};

const ROD_1_7: i16 = 1;
const ROD_1_8: i16 = 2;



fn side(left: bool) -> f32 {
    if left { -1.0 } else { 1.0 }
}

fn shift(x: f32, y: f32, z: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(x, y, z))
}

fn size(v: f32) -> Mat4 {
    Mat4::from_scale(Vec3::splat(v))
}

fn x(degrees: f32) -> Mat4 {
    Mat4::from_rotation_x(degrees.to_radians())
}

fn y(degrees: f32) -> Mat4 {
    Mat4::from_rotation_y(degrees.to_radians())
}

fn z(degrees: f32) -> Mat4 {
    Mat4::from_rotation_z(degrees.to_radians())
}

pub fn mirrored(d: f32, [pitch, yaw, roll]: [f32; 3]) -> Mat4 {
    x(pitch) * y(d * yaw) * z(d * roll)
}

pub fn legacy_transform(moved: &Moved) -> Mat4 {
    let [rx, ry, rz] = moved.rotation;
    Mat4::from_translation(Vec3::from_array(moved.offset))
        * x(rx)
        * y(ry)
        * z(rz)
        * size(moved.scale)
}



pub const FLAT: Vec3 = Vec3::new(1.0, 1.0, 1e-3);

fn name(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

fn is_sword(id: &str) -> bool {
    id.ends_with("_sword")
}

pub fn is_rod(id: &str) -> bool {
    matches!(
        name(id),
        "fishing_rod" | "carrot_on_a_stick" | "warped_fungus_on_a_stick"
    )
}

fn is_handheld(id: &str) -> bool {
    ["_axe", "_pickaxe", "_shovel", "_hoe", "_sword"]
        .iter()
        .any(|tool| id.ends_with(tool))
        || is_rod(id)
        || matches!(
            name(id),
            "mace" | "trident" | "stick" | "breeze_rod" | "blaze_rod"
        )
}

fn is_thin_block(id: &str) -> bool {
    id.ends_with("_carpet")
        || id.ends_with("_trapdoor")
        || id.ends_with("_pressure_plate")
        || matches!(name(id), "snow" | "daylight_detector")
}

fn is_skull(id: &str) -> bool {
    id.ends_with("_skull") || id.ends_with("_head")
}

fn is_blacklisted(id: &str) -> bool {
    is_skull(id)
        || id.ends_with("_banner")
        || id.ends_with("_bed")
        || id.ends_with("_spear")
        || id.ends_with("lightning_rod")
        || matches!(name(id), "shield" | "end_rod" | "crossbow")
}

fn is_block_3d(id: &str, uses_block_light: bool) -> bool {
    uses_block_light
        && !is_handheld(id)
        && !matches!(name(id), "shield" | "spyglass" | "bow" | "crossbow")
}



fn display_place(state: &ItemRenderState) -> Vec3 {
    state.layers.first().map_or(Vec3::ZERO, |layer| {
        layer.matrix.transform_point3(Vec3::splat(0.5))
    })
}

fn keeps_display(state: &ItemRenderState, scale: f32, [tx, ty, tz]: [f32; 3]) -> bool {
    state.layers.first().is_some_and(|layer| {
        let place = display_place(state);
        (layer.matrix.x_axis.truncate().length() - scale).abs() < 1e-3
            && (place.x.abs() - tx.abs() / 16.0).abs() < 1e-3
            && (place.y - ty / 16.0).abs() < 1e-3
            && (place.z - tz / 16.0).abs() < 1e-3
    })
}



fn flat_place(d: f32) -> Mat4 {
    let radians = 0.436_332_32_f32;
    size(0.6)
        * y(d * 275.0)
        * z(d * 25.0)
        * shift(
            d * (-0.2 * radians.sin() + 0.4375),
            -0.2 * radians.cos() + 0.4375,
            0.03125,
        )
        * size(1.0 / 0.68)
        * z(d * -25.0)
        * y(d * 90.0)
        * shift(d * -1.13 / 16.0, -3.2 / 16.0, -1.13 / 16.0)
}

fn lunar_item(id: &str, d: f32) -> Mat4 {
    if is_sword(id) {
        shift(0.0, 0.0, -0.02) * z(-d)
    } else if id.ends_with("potion") {
        shift(d * -0.0225, -0.02, 0.0) * z(d)
    } else if is_rod(id) {
        shift(d * 0.08, -0.0275, -0.33) * Mat4::from_scale(Vec3::new(0.95, 1.0, 1.0))
    } else if name(id) == "bow" {
        y(d * 0.9)
    } else if id.ends_with("_carpet") || name(id) == "snow" {
        shift(0.0, -0.25, 0.0)
    } else {
        Mat4::IDENTITY
    }
}

fn lunar_bow(d: f32) -> Mat4 {
    y(d * 45.0) * shift(d * -0.08, 0.0, -0.07) * z(-d) * y(d * -45.0)
}

fn lunar_block_hit(d: f32) -> Mat4 {
    shift(d * -0.55, 0.2, 0.1) * size(0.85) * z(-d) * x(1.0) * y(d * 2.0)
}

fn bow_draw(d: f32, ticks_used: f32) -> Mat4 {
    let power = ticks_used / 20.0;
    let power = ((power * power + power * 2.0) / 3.0).min(1.0);
    let stretch = Mat4::from_scale(Vec3::new(1.0, 1.0, 1.0 + power * 0.2));
    let turn = z(d * -335.0) * y(d * -50.0);
    let vanilla = stretch * y(d * -45.0);
    vanilla.inverse() * turn * stretch * turn.inverse() * y(d * -45.0)
}

fn sword_block(places: &Places, d: f32, inverse_height: f32) -> Mat4 {
    let [bx, by, bz] = places.block_offset;
    let mut m = Mat4::IDENTITY;
    if places.lunar_block {
        m *= shift(0.0, (0.2 - inverse_height) * -0.6, 0.0);
    }
    m *= y(d * 45.0)
        * size(0.4)
        * shift(d * (-0.5 + bx), 0.2 + by, bz)
        * mirrored(d, places.block_rotation)
        * y(d * 30.0)
        * x(-80.0)
        * y(d * 60.0);
    if places.lunar_block {
        m *= lunar_block_hit(d);
    }
    m * size(places.block_scale) * size(1.0 / 0.4) * y(d * -45.0)
}



pub fn posed(
    places: &Places,
    id: &str,
    left: bool,
    inverse_height: f32,
    pose: ItemPose,
    drawn: Mat4,
) -> Mat4 {
    let d = side(left);
    let old = places.old && !places.lunar;
    let mut m = drawn;
    match pose {
        ItemPose::Block if name(id) != "shield" && (old || places.lunar_block) => {
            let vanilla = item_pose(left, 0.0, 0.0, ItemPose::Using).inverse()
                * item_pose(left, 0.0, 0.0, ItemPose::Block);
            m = drawn * vanilla.inverse() * sword_block(places, d, inverse_height);
        }
        ItemPose::Bow { ticks_used } if old => m = drawn * bow_draw(d, ticks_used),
        _ => {}
    }
    if !places.lunar {
        return m;
    }
    if matches!(pose, ItemPose::Bow { .. }) {
        let arm = item_pose(left, inverse_height, 0.0, ItemPose::Using);
        m = arm * lunar_bow(d) * arm.inverse() * m;
    }
    let before = match pose {
        ItemPose::Eat { .. } => {
            item_pose(left, inverse_height, 0.0, pose)
                * item_pose(left, inverse_height, 0.0, ItemPose::Using).inverse()
        }
        _ => Mat4::IDENTITY,
    };
    before * lunar_item(id, d) * before.inverse() * m
}



pub fn first_person(places: &Places, id: &str, state: &ItemRenderState, left: bool) -> Mat4 {
    let d = side(left);
    let rod = is_rod(id);
    let mut m = Mat4::IDENTITY;
    if places.rod == ROD_1_7 && rod {
        m *= y(d * 180.0);
    }
    let flat = !state.layers.is_empty()
        && if rod {
            keeps_display(state, 0.68, [0.0, 1.6, 0.8])
        } else {
            state
                .layers
                .iter()
                .all(|layer| is_modern_flat_display(&layer.matrix, left))
        };
    if places.old
        && !places.lunar
        && !(places.lunar_block && is_sword(id))
        && flat
        && !is_blacklisted(id)
        && !is_block_3d(id, state.uses_block_light())
    {
        m *= flat_place(d);
    }
    if places.heads && is_skull(id) {
        m *= y(45.0) * size(0.4) * y(-180.0) * shift(0.0, 0.25, 0.0) * size(1.125);
    }
    if places.rod != 0 && rod {
        let place = display_place(state);
        if places.rod <= ROD_1_8 {
            m *= shift(0.070_625, 0.1, 0.020_625);
        }
        if places.rod == ROD_1_7 {
            m *= Mat4::from_translation(place) * y(180.0) * Mat4::from_translation(-place);
        }
    }
    if places.thin && is_thin_block(id) {
        m *= shift(0.0, -4.2 / 16.0, 0.0);
    }
    m
}



pub fn hand(held: &Held, left: bool) -> Mat4 {
    let d = side(left);
    let [ox, oy, oz] = held.offset;
    shift(d * 0.56, -0.52, -0.72)
        * shift(d * ox, oy, oz)
        * y(d * 45.0)
        * size(held.scale)
        * y(d * -45.0)
        * shift(d * -0.56, 0.52, 0.72)
}



pub const THIRD_TOOLS: u32 = 1;
pub const THIRD_ALL: u32 = 2;
pub const THIRD_MOBS: u32 = 4;
pub const THIRD_ROD: u32 = 8;
pub const THIRD_THIN: u32 = 16;
pub const THIRD_BLOCK: u32 = 32;

#[derive(Clone, Copy, Debug, Default)]
pub struct Holder {
    pub left: bool,
    pub avatar: bool,
    pub blocks: bool,
    pub cast_stick: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Block,
    Bow,
    Rod,
    Tool,
    Other,
}

fn shape(id: &str, state: &ItemRenderState, cast_stick: bool) -> Shape {
    if is_block_3d(id, state.uses_block_light()) {
        Shape::Block
    } else if name(id) == "bow" {
        Shape::Bow
    } else if is_rod(id) && !cast_stick {
        Shape::Rod
    } else if is_handheld(id) {
        Shape::Tool
    } else {
        Shape::Other
    }
}

fn keeps_third_display(shape: Shape, state: &ItemRenderState) -> bool {
    match shape {
        Shape::Block => keeps_display(state, 0.375, [0.0, 2.5, 0.0]),
        Shape::Bow => keeps_display(state, 0.9, [-1.0, -2.0, 2.5]),
        Shape::Rod => keeps_display(state, 0.85, [0.0, 4.0, 2.5]),
        Shape::Tool => keeps_display(state, 0.85, [0.0, 4.0, 0.5]),
        Shape::Other => keeps_display(state, 0.55, [0.0, 3.0, 1.0]),
    }
}

pub fn third_person(looks: u32, id: &str, state: &ItemRenderState, by: Holder) -> Mat4 {
    let d = side(by.left);
    let thin = if looks & THIRD_THIN != 0 && is_thin_block(id) {
        shift(0.0, 0.0, -2.0 / 16.0)
    } else {
        Mat4::IDENTITY
    };
    let shape = shape(id, state, by.cast_stick);
    let old = looks & (THIRD_TOOLS | THIRD_ALL) != 0
        && (by.avatar || looks & THIRD_MOBS != 0)
        && (looks & THIRD_ALL != 0 || shape != Shape::Other)
        && keeps_third_display(shape, state);
    let rod = looks & THIRD_ROD != 0 && is_rod(id);
    let blocks = looks & THIRD_BLOCK != 0 && by.blocks;
    if !(old || rod || blocks) || is_blacklisted(id) || name(id) == "spyglass" {
        return thin;
    }
    let vanilla = x(-90.0) * y(180.0) * shift(d / 16.0, 2.0 / 16.0, -10.0 / 16.0);
    let mut m = vanilla.inverse() * shift(-d / 16.0, 0.4375, 1.0 / 16.0);
    let tool = shift(d * -0.0625, 0.1875, 0.0)
        * size(0.625)
        * x(180.0)
        * x(100.0)
        * y(d * -145.0)
        * shift(-0.011_765_625, 0.0, 0.002_125);
    m *= match shape {
        Shape::Block => {
            shift(0.0, 0.1875, -0.3125)
                * x(20.0)
                * y(d * 45.0)
                * Mat4::from_scale(Vec3::new(-0.375, -0.375, 0.375))
        }
        Shape::Bow => {
            shift(0.0, 0.125, 0.3125)
                * y(d * -20.0)
                * shift(d * -0.0625, 0.0, 0.0)
                * size(0.625)
                * x(180.0)
                * x(100.0)
                * y(d * -145.0)
                * shift(-0.011_765_625, 0.0, 0.002_125)
        }
        Shape::Rod | Shape::Tool => {
            let mut held = Mat4::IDENTITY;
            if shape == Shape::Rod {
                held *= z(d * 180.0) * shift(0.0, -0.125, 0.0);
            }
            if by.blocks {
                held *= shift(d * 0.05, 0.0, -0.1) * y(d * -50.0) * x(-10.0) * z(d * -60.0);
            }
            held * tool
        }
        Shape::Other => {
            shift(d * 0.25, 0.1875, -0.1875) * size(0.375) * z(d * 60.0) * x(-90.0) * z(d * 20.0)
        }
    };
    if shape != Shape::Block {
        m *= shift(0.0, -0.3, 0.0)
            * size(1.5)
            * y(d * 50.0)
            * z(d * 335.0)
            * shift(d * -0.9375, -0.0625, 0.0)
            * y(d * 180.0)
            * shift(d * -0.5, 0.5, 0.03125);
    }
    m *= match shape {
        Shape::Block => {
            size(1.0 / 0.375) * y(d * -45.0) * x(-75.0) * shift(0.0, -2.5 / 16.0, 0.0)
        }
        Shape::Bow => {
            size(1.0 / 0.9)
                * z(d * 40.0)
                * y(d * -260.0)
                * x(80.0)
                * shift(d * 0.0625, 2.0 / 16.0, -2.5 / 16.0)
        }
        Shape::Tool => {
            size(1.0 / 0.85)
                * z(d * -55.0)
                * y(d * 90.0)
                * shift(0.0, -4.0 / 16.0, -0.5 / 16.0)
        }
        Shape::Rod => {
            size(1.0 / 0.85)
                * z(d * -55.0)
                * y(d * 90.0)
                * y(d * -180.0)
                * shift(0.0, -4.0 / 16.0, -0.5 / 16.0)
                * shift(0.0, 0.0, -2.0 / 16.0)
        }
        Shape::Other => size(1.0 / 0.55) * shift(0.0, -3.0 / 16.0, -1.0 / 16.0),
    };
    m * thin
}



#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Places = Places {
        old: false,
        lunar: false,
        lunar_block: false,
        thin: false,
        heads: false,
        rod: 0,
        block_offset: [0.0; 3],
        block_rotation: [0.0; 3],
        block_scale: 1.0,
    };

    #[test]
    fn an_undrawn_bow_keeps_its_pose() {
        assert!(bow_draw(1.0, 0.0).abs_diff_eq(Mat4::IDENTITY, 1e-5));
        assert!(!bow_draw(1.0, 20.0).abs_diff_eq(Mat4::IDENTITY, 1e-3));
    }

    #[test]
    fn nothing_moves_without_an_option() {
        for pose in [ItemPose::Block, ItemPose::Bow { ticks_used: 9.0 }] {
            let vanilla = item_pose(false, 0.2, 0.0, pose);
            let ours = posed(&NONE, "minecraft:iron_sword", false, 0.2, pose, vanilla);
            assert_eq!(ours, vanilla);
        }
    }

    #[test]
    fn a_shield_never_blocks_as_a_sword() {
        let old = Places { old: true, ..NONE };
        let vanilla = item_pose(false, 0.0, 0.0, ItemPose::Block);
        let shield = posed(&old, "minecraft:shield", false, 0.0, ItemPose::Block, vanilla);
        assert_eq!(shield, vanilla);
        let sword = posed(&old, "minecraft:iron_sword", false, 0.0, ItemPose::Block, vanilla);
        assert!(!sword.abs_diff_eq(vanilla, 1e-3));
    }

    #[test]
    fn items_have_one_family() {
        assert!(is_skull("minecraft:player_head") && !is_skull("minecraft:headstone"));
        assert!(is_thin_block("minecraft:oak_trapdoor") && !is_thin_block("minecraft:snow_block"));
        assert!(!is_block_3d("minecraft:trident", true));
        assert!(is_block_3d("minecraft:stone", true));
    }
}
