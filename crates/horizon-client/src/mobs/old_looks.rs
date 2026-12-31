// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2024-2027 lowercasebtw
// Copyright (C) 2024-2027 mixces
// Copyright (C) 2024-2027 Contributors to the project retain their copyright

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static RED_ARMOUR: AtomicBool = AtomicBool::new(false);
static BACKWARDS_WALK: AtomicBool = AtomicBool::new(false);

static BLOCK_ARM: AtomicBool = AtomicBool::new(false);
static BOW_ARMS: AtomicBool = AtomicBool::new(false);

static THIRD: AtomicU32 = AtomicU32::new(0);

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
    fn the_old_body_turns_toward_a_backwards_walk() {
        assert_eq!(body_yaw(0.0, 0.0, 0.0), 0.0);
        let mut body = 0.0;
        for _ in 0..40 {
            body = body_yaw(body, 0.0, 180.0);
        }
        assert!((50.0..=75.0).contains(&body.abs()), "{body}");
    }
}
