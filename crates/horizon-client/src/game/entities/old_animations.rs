// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2024-2027 lowercasebtw
// Copyright (C) 2024-2027 mixces
// Copyright (C) 2024-2027 Contributors to the project retain their copyright
// https://github.com/Polyfrost/OverflowAnimationsV2 at 82141b6df19f876ba2103ea9fa63b068d44e1b8d
// Translated from MixinFirstPersonHandsAndItemsRenderer_FirstPersonItemPositions.java,
// MixinFirstPersonHandsAndItems_EquipAnimationChecks.java, MixinMinecraft_EquipUseLogic.java,
// MixinLivingEntity_ItemSwing.java, FirstPersonUtil.kt, EntityUtil.kt and SwingUtil.kt

use super::{Game, Screen};
use glam::{Mat4, Vec3};
use horizon_client::{
    first_person::{Hand, ItemPose, SwingAnimation, SwingState, item_pose, swing_duration},
    items::ItemStack,
    pvp::{Eat, Held},
};
use horizon_client::old_item_places::mirrored;
use horizon_core::geometry::trig::Mth;
use std::f32::consts::{PI, TAU};

fn shown_duration(
    animation: SwingAnimation,
    haste: Option<i32>,
    fatigue: Option<i32>,
    speed: i16,
) -> i32 {
    let ticks = swing_duration(animation, haste, fatigue);
    (ticks as f32 * 100.0 / f32::from(speed)).round().max(1.0) as i32
}

fn side(left: bool) -> f32 {
    if left { -1.0 } else { 1.0 }
}

fn arm(left: bool, inverse_height: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(
        side(left) * 0.56,
        -0.52 - inverse_height * 0.6,
        -0.72,
    ))
}

fn swing_move(path: [f32; 3], left: bool, attack: f32) -> Mat4 {
    let root = attack.sqrt();
    Mat4::from_translation(Vec3::new(
        side(left) * -0.4 * (root * PI).msin() * path[0],
        0.2 * (root * TAU).msin() * path[1],
        -0.2 * (attack * PI).msin() * path[2],
    ))
}

fn swing_turn(left: bool, attack: f32) -> Mat4 {
    let s = side(left);
    let root = (attack.sqrt() * PI).msin();
    Mat4::from_rotation_y((s * (45.0 - (attack * attack * PI).msin() * 20.0)).to_radians())
        * Mat4::from_rotation_z((s * root * -20.0).to_radians())
        * Mat4::from_rotation_x((root * -80.0).to_radians())
        * Mat4::from_rotation_y((s * -45.0).to_radians())
}

fn swing_parts(
    path: [f32; 3],
    turns: bool,
    left: bool,
    arm: Mat4,
    attack: f32,
    rest: Mat4,
) -> Mat4 {
    let mut m = rest;
    if turns {
        m = arm * swing_turn(left, attack) * arm.inverse() * m;
    }
    if path != [0.0; 3] {
        m = swing_move(path, left, attack) * m;
    }
    m
}



fn eat_move(eat: &Eat, left: bool, remaining: f32, duration: f32, partial: f32) -> Mat4 {
    let s = side(left);
    let time = remaining - partial + 1.0;
    let fraction = time / duration;
    let [x, y, z] = eat.offset;
    let [pitch, yaw, roll] = eat.rotation;
    let mut m = Mat4::from_translation(Vec3::new(s * x, y, z));
    if fraction < 0.8 {
        let bob = ((time / 4.0 * PI).mcos() * 0.1).abs() * eat.bob;
        m *= Mat4::from_translation(Vec3::new(0.0, bob, 0.0));
    }
    let power = 27.0 * f64::from(eat.speed);
    let jiggle = 1.0 - horizon_core::jmath::pow(f64::from(fraction), power) as f32;
    m * Mat4::from_translation(Vec3::new(jiggle * eat.centring * s, jiggle * -0.5, 0.0))
        * mirrored(s, [pitch, yaw, roll])
        * Mat4::from_rotation_y((s * jiggle * 90.0).to_radians())
        * Mat4::from_rotation_x((jiggle * eat.pitch).to_radians())
        * Mat4::from_rotation_z((s * jiggle * eat.roll).to_radians())
}

fn placed(held: &Held, left: bool, arm: Mat4, m: Mat4) -> Mat4 {
    let s = side(left);
    let [x, y, z] = held.offset;
    let [pitch, yaw, roll] = held.rotation;
    arm * Mat4::from_translation(Vec3::new(s * x, y, z))
        * Mat4::from_scale(Vec3::splat(held.scale))
        * arm.inverse()
        * m
        * Mat4::from_rotation_x(pitch.to_radians())
        * Mat4::from_rotation_y((s * yaw).to_radians())
        * Mat4::from_rotation_z((s * roll).to_radians())
}

pub(in crate::game) fn held_pose(
    held: &Held,
    left: bool,
    inverse_height: f32,
    attack: f32,
    pose: ItemPose,
    swings_already: bool,
    draw: impl Fn(f32) -> Mat4,
) -> Mat4 {
    let arm = arm(left, inverse_height);
    let path = if held.swing_moves {
        held.swing_path
    } else {
        [0.0; 3]
    };
    let m = match pose {
        ItemPose::Swing if !swings_already && !(held.swing_turns && path == [1.0; 3]) => {
            swing_parts(
                path,
                held.swing_turns,
                left,
                arm,
                attack,
                draw(0.0),
            )
        }
        ItemPose::Using | ItemPose::Block | ItemPose::Bow { .. }
            if held.use_swing && !swings_already =>
        {
            swing_parts([0.0; 3], true, left, arm, attack, draw(attack))
        }
        ItemPose::Eat { .. } if held.use_swing => {
            let eaten = item_pose(left, inverse_height, 0.0, pose);
            swing_parts([0.0; 3], true, left, eaten, attack, draw(attack))
        }
        _ => draw(attack),
    };
    let m = match pose {
        ItemPose::Eat {
            remaining,
            duration,
            partial,
        } if held.eat != Eat::VANILLA => {
            let vanilla = eat_move(&Eat::VANILLA, left, remaining, duration, partial);
            eat_move(&held.eat, left, remaining, duration, partial)
                * arm
                * Mat4::from_scale(Vec3::splat(held.eat.scale))
                * arm.inverse()
                * vanilla.inverse()
                * m
        }
        _ => m,
    };
    placed(held, left, arm, m)
}

pub(in crate::game) fn old_equip(
    version: i16,
    visible: &(usize, Option<ItemStack>),
    held: &(usize, Option<ItemStack>),
    using: bool,
) -> (bool, bool) {
    match (&visible.1, &held.1) {
        (None, None) => (true, false),
        (Some(a), Some(b))
            if a.item == b.item && (a.damage == b.damage || (visible.0 == held.0 && using)) =>
        {
            (true, version == 1 && visible.0 != held.0)
        }
        _ => (false, true),
    }
}



fn quiet_when_used(id: &str) -> bool {
    let id = id.strip_prefix("minecraft:").unwrap_or(id);
    id.ends_with("bucket")
        || id.ends_with("_egg") && !id.ends_with("spawn_egg")
        || matches!(
            id,
            "shears"
                | "ender_pearl"
                | "snowball"
                | "egg"
                | "experience_bottle"
                | "splash_potion"
                | "lingering_potion"
                | "wind_charge"
                | "fire_charge"
                | "firework_rocket"
                | "arrow"
                | "spectral_arrow"
                | "tipped_arrow"
        )
}



impl Game<'_> {
    pub(in crate::game) fn pvp_note_used_items(&mut self) {
        if self.settings.extras.pvp.ported.hide_throw_swing != 0 {
            self.pvp.quiet_items = [self.held(), self.offhand.as_ref()]
                .map(|stack| stack.is_some_and(|s| quiet_when_used(&s.item)));
        }
    }



    fn pvp_hides_swing(&self, hand: Hand) -> bool {
        let ported = &self.settings.extras.pvp.ported;
        if self.click_animations.is_none() {
            return false;
        }
        (ported.hide_throw_swing != 0 && self.pvp.quiet_items[usize::from(hand == Hand::Off)])
            || (ported.hide_entity_swing != 0 && self.entity_targeted())
    }



    pub(in crate::game) fn pvp_shown_swing(&self) -> &SwingState {
        if self.settings.extras.pvp.ported.fakes_swing() {
            &self.pvp.shown_swing
        } else {
            &self.swing
        }
    }

    pub(in crate::game) fn pvp_show_swing(&mut self, hand: Hand, animation: SwingAnimation) {
        let ported = self.settings.extras.pvp.ported;
        if !ported.fakes_swing() || self.lan_acting.is_some() || self.pvp_hides_swing(hand) {
            return;
        }
        let (haste, fatigue) = self.dig_amplifiers();
        let duration = shown_duration(
            animation,
            haste.filter(|_| ported.swing_ignores_haste == 0),
            fatigue.filter(|_| ported.swing_ignores_fatigue == 0),
            ported.swing_speed,
        );
        self.pvp
            .shown_swing
            .start_if_able(hand, animation, duration);
    }

    pub(in crate::game) fn pvp_missed_swing(&mut self) {
        if self.settings.extras.pvp.ported.miss_swing != 0 {
            self.pvp_show_swing(Hand::Main, SwingAnimation::DEFAULT);
        }
    }

    pub(in crate::game) fn pvp_tick_swing(&mut self) {
        let ported = self.settings.extras.pvp.ported;
        if !ported.fakes_swing() {
            return;
        }
        self.pvp.shown_swing.tick();
        if ported.use_swing | ported.always_use_swing == 0
            || !self.left
            || self.screen != Screen::Playing
        {
            return;
        }
        let Some(hand) = self.used_hand() else {
            return;
        };
        if (hand == Hand::Main || ported.off_hand_use_swing != 0)
            && (ported.always_use_swing != 0
                || (!self.entity_targeted() && self.pick().is_some()))
        {
            self.pvp_show_swing(hand, SwingAnimation::DEFAULT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Held = Held {
        scale: 1.0,
        offset: [0.0; 3],
        rotation: [0.0; 3],
        swing_moves: true,
        swing_turns: true,
        use_swing: false,
        swing_path: [1.0; 3],
        eat: Eat::VANILLA,
    };

    fn posed(held: &Held, left: bool, attack: f32, pose: ItemPose) -> Mat4 {
        held_pose(held, left, 0.2, attack, pose, false, |attack| {
            item_pose(left, 0.2, attack, pose)
        })
    }

    #[test]
    fn the_two_parts_of_a_swing_make_vanillas_swing() {
        for left in [false, true] {
            for attack in [0.0, 0.1, 0.5, 0.9] {
                let rest = item_pose(left, 0.2, 0.0, ItemPose::Swing);
                let whole = swing_parts([1.0; 3], true, left, arm(left, 0.2), attack, rest);
                let vanilla = item_pose(left, 0.2, attack, ItemPose::Swing);
                assert!(whole.abs_diff_eq(vanilla, 1e-5), "{left} {attack}");
                assert!(posed(&PLAIN, left, attack, ItemPose::Swing).abs_diff_eq(vanilla, 1e-5));
            }
        }
    }

    #[test]
    fn a_swing_without_its_parts_keeps_the_item_still() {
        let still = Held {
            swing_moves: false,
            swing_turns: false,
            ..PLAIN
        };
        let rest = item_pose(false, 0.2, 0.0, ItemPose::Swing);
        assert!(posed(&still, false, 0.5, ItemPose::Swing).abs_diff_eq(rest, 1e-5));
    }

    #[test]
    fn an_item_in_use_moves_only_while_the_arm_swings() {
        let swings = Held {
            use_swing: true,
            ..PLAIN
        };
        let eat = ItemPose::Eat {
            remaining: 10.0,
            duration: 32.0,
            partial: 0.5,
        };
        for pose in [ItemPose::Using, ItemPose::Block, eat] {
            let vanilla = item_pose(false, 0.2, 0.0, pose);
            assert!(posed(&swings, false, 0.0, pose).abs_diff_eq(vanilla, 1e-4));
            assert!(!posed(&swings, false, 0.5, pose).abs_diff_eq(vanilla, 1e-2));
            assert!(posed(&PLAIN, false, 0.5, pose).abs_diff_eq(vanilla, 1e-4));
        }
    }

    #[test]
    fn the_vanilla_eat_settings_make_vanillas_pose() {
        let (remaining, duration, partial) = (10.0, 32.0, 0.5);
        let pose = ItemPose::Eat {
            remaining,
            duration,
            partial,
        };
        for left in [false, true] {
            let ours = eat_move(&Eat::VANILLA, left, remaining, duration, partial) * arm(left, 0.2);
            assert!(ours.abs_diff_eq(item_pose(left, 0.2, 0.0, pose), 1e-5));
        }
    }

    #[test]
    fn an_offset_moves_the_item_and_a_size_scales_it_about_the_hand() {
        let held = Held {
            scale: 0.5,
            offset: [0.1, 0.2, -0.3],
            ..PLAIN
        };
        let hand = posed(&held, false, 0.0, ItemPose::Swing);
        let at = hand.transform_point3(Vec3::ZERO);
        assert!(at.abs_diff_eq(Vec3::new(0.66, -0.44, -1.02), 1e-5), "{at}");
        let up = hand.transform_vector3(Vec3::Y);
        assert!((up.length() - 0.5).abs() < 1e-5);
    }

    #[test]
    fn the_shown_duration_follows_the_options_only() {
        let whack = SwingAnimation::DEFAULT;
        assert_eq!(shown_duration(whack, None, None, 100), 6);
        assert_eq!(shown_duration(whack, None, None, 50), 12);
        assert_eq!(shown_duration(whack, None, None, 200), 3);
        assert_eq!(shown_duration(whack, Some(1), None, 100), 4);
        assert_eq!(shown_duration(whack, Some(9), None, 100), 1);
        assert_eq!(shown_duration(whack, None, Some(0), 100), 8);
    }
}
