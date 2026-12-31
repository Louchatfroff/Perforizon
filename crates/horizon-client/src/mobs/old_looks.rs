// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2024-2027 lowercasebtw
// Copyright (C) 2024-2027 mixces
// Copyright (C) 2024-2027 Contributors to the project retain their copyright
// https://github.com/Polyfrost/OverflowAnimationsV2 at 82141b6df19f876ba2103ea9fa63b068d44e1b8d
// Translated from MixinHumanoidModel.java, MixinLivingEntityRenderer.java, MixinCapeLayer_Position.java,
// MixinCapeLayer_DamageTintCape.java, MixinPlayerModel_SlimArmPosition.java,
// MixinAvatarRenderer_FixSneakFeetPosition.java, MixinLivingEntity_ViewBobbingTilt.java,
// rotations/MixinLivingEntity.java, MixinFlameFeatureRenderer_OldFlameDimensions.java
// and MixinLivingEntity_Particles.java

use crate::particles::{ParticleOptions, ParticleType};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static RED_ARMOUR: AtomicBool = AtomicBool::new(false);
static BACKWARDS_WALK: AtomicBool = AtomicBool::new(false);

static BLOCK_ARM: AtomicBool = AtomicBool::new(false);
static BOW_ARMS: AtomicBool = AtomicBool::new(false);

static THIRD: AtomicU32 = AtomicU32::new(0);

pub const SNEAK_FEET: u32 = 1;
pub const HEAD_SNAP: u32 = 2;
pub const DEAD_LIMBS: u32 = 4;
pub const THIN_ARMS: u32 = 8;
pub const LOCKED_BLOCK_ARM: u32 = 16;
pub const WAVY_ARMS: u32 = 32;
pub const MIRROR_SWING: u32 = 64;
pub const OLD_CAPE: u32 = 128;
pub const CAPE_FREE_LEAN: u32 = 256;
pub const CAPE_NO_SWING: u32 = 512;
pub const CAPE_ON_BACK: u32 = 1024;
pub const CAPE_SNEAK: u32 = 2048;
pub const RED_CAPE: u32 = 4096;
pub const OLD_FLAMES: u32 = 8192;
pub const TURNED_PLAYERS: u32 = 16384;
pub const TURNED_ALL: u32 = 32768;

static BODY: AtomicU32 = AtomicU32::new(0);

pub fn set_body(looks: u32) {
    BODY.store(looks, Ordering::Relaxed);
}

pub fn lowered(crouching: bool) -> bool {
    crouching && !body(SNEAK_FEET)
}

pub fn body(look: u32) -> bool {
    BODY.load(Ordering::Relaxed) & look != 0
}

pub fn turned(player: bool) -> bool {
    body(if player { TURNED_PLAYERS } else { TURNED_ALL })
}

pub fn flame_size(player: bool, width: f32, height: f32) -> (f32, f32) {
    if player && body(OLD_FLAMES) {
        (0.6, 1.8)
    } else {
        (width, height)
    }
}

pub fn flame_raise(old_sneak: bool) -> f32 {
    if old_sneak { 0.140_625 } else { 0.296_875 }
}

pub fn blend_swirls(list: &mut Vec<ParticleOptions>, color: Option<u32>, ambient: bool) {
    let mixed = color.map_or_else(
        || {
            let shown = list.iter().filter(|p| p.ty == ParticleType::EntityEffect);
            let count = shown.clone().count().max(1) as f32;
            [0, 1, 2].map(|i| shown.clone().map(|p| p.color[i]).sum::<f32>() / count)
        },
        |rgb| [16, 8, 0].map(|shift| (rgb >> shift & 255) as f32 / 255.0),
    );
    list.clear();
    if mixed != [0.0; 3] {
        let [red, green, blue] = mixed;
        let alpha = if ambient { 38.0 / 255.0 } else { 1.0 };
        list.push(ParticleOptions::colored(
            ParticleType::EntityEffect,
            [red, green, blue, alpha],
        ));
    }
}



pub fn set_third_places(looks: u32) {
    THIRD.store(looks, Ordering::Relaxed);
}

pub fn third_places() -> u32 {
    THIRD.load(Ordering::Relaxed)
}



pub fn set(red_armour: bool, backwards_walk: bool, block_arm: bool, bow_arms: bool) {
    RED_ARMOUR.store(red_armour, Ordering::Relaxed);
    BACKWARDS_WALK.store(backwards_walk, Ordering::Relaxed);
    BLOCK_ARM.store(block_arm, Ordering::Relaxed);
    BOW_ARMS.store(bow_arms, Ordering::Relaxed);
}

pub fn red_armour() -> bool {
    RED_ARMOUR.load(Ordering::Relaxed)
}

pub fn backwards_walk() -> bool {
    BACKWARDS_WALK.load(Ordering::Relaxed)
}

pub(super) fn block_arm() -> bool {
    BLOCK_ARM.load(Ordering::Relaxed)
}

pub(super) fn bow_arms() -> bool {
    BOW_ARMS.load(Ordering::Relaxed)
}

pub(super) fn block_pitch(pitch: f32) -> f32 {
    pitch * 0.5 - std::f32::consts::PI / 5.0
}

pub(super) fn armour_overlay(overlay: u32, hurt: bool) -> u32 {
    if hurt && matches!(overlay, 0 | super::render::ARMOR_GLINT) {
        1
    } else {
        overlay
    }
}

pub fn fall_tilt(tilt: f32, resting: bool, velocity_y: f64) -> f32 {
    let target = if resting {
        0.0
    } else {
        ((-velocity_y * f64::from(0.2_f32)).atan() * 15.0) as f32
    };
    tilt + 0.8 * (target - tilt)
}

pub fn body_yaw(body: f32, look: f32, target: f32) -> f32 {
    use crate::camera::wrap_degrees;
    let eased = body + wrap_degrees(target - body) * 0.3;
    let turn = wrap_degrees(look - eased).clamp(-75.0, 75.0);
    let body = look - turn;
    if turn.abs() > 50.0 {
        body + turn * 0.2
    } else {
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armour_turns_red_only_while_hurt() {
        let glint = super::super::render::ARMOR_GLINT;
        let glint_only = super::super::render::ARMOR_GLINT_ONLY;
        assert_eq!(armour_overlay(glint, false), glint);
        assert_eq!(armour_overlay(0, false), 0);
        assert_eq!(
            (armour_overlay(0, true), armour_overlay(glint, true)),
            (1, 1)
        );
        assert_eq!(armour_overlay(glint_only, true), glint_only);
    }

    #[test]
    fn the_view_tilts_only_in_the_air() {
        assert_eq!(fall_tilt(0.0, true, -1.0), 0.0);
        assert!(fall_tilt(0.0, false, -1.0) > 0.0);
        assert!(fall_tilt(0.0, false, 0.42) < 0.0);
    }

    #[test]
    fn the_old_body_turns_toward_a_backwards_walk() {
        assert_eq!(body_yaw(0.0, 0.0, 0.0), 0.0);
        let mut body = 0.0;
        for _ in 0..40 {
            body = body_yaw(body, 0.0, 180.0);
        }
        assert!((50.0..=75.0).contains(&body.abs()), "{body}");
    }
}
