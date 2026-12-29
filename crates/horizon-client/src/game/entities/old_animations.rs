// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2024-2027 lowercasebtw
// Copyright (C) 2024-2027 mixces
// Copyright (C) 2024-2027 Contributors to the project retain their copyright

use super::{Game, Screen};
use glam::{Mat4, Vec3};
use horizon_client::{
    first_person::{Hand, ItemPose, SwingAnimation, SwingState, item_pose, swing_duration},
    pvp::Held,
};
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

fn swing_move(left: bool, attack: f32) -> Mat4 {
    let root = attack.sqrt();
    Mat4::from_translation(Vec3::new(
        side(left) * -0.4 * (root * PI).msin(),
        0.2 * (root * TAU).msin(),
        -0.2 * (attack * PI).msin(),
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

fn swing_parts(moves: bool, turns: bool, left: bool, arm: Mat4, attack: f32, rest: Mat4) -> Mat4 {
    let mut m = rest;
    if turns {
        m = arm * swing_turn(left, attack) * arm.inverse() * m;
    }
    if moves {
        m = swing_move(left, attack) * m;
    }
    m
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
    let m = match pose {
        ItemPose::Swing if !swings_already && !(held.swing_moves && held.swing_turns) => {
            swing_parts(
                held.swing_moves,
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
            swing_parts(false, true, left, arm, attack, draw(attack))
        }
        ItemPose::Eat { .. } if held.use_swing => {
            let eaten = item_pose(left, inverse_height, 0.0, pose);
            swing_parts(false, true, left, eaten, attack, draw(attack))
        }
        _ => draw(attack),
    };
    placed(held, left, arm, m)
}



impl Game<'_> {
    pub(in crate::game) fn pvp_shown_swing(&self) -> &SwingState {
        if self.settings.extras.pvp.ported.fakes_swing() {
            &self.pvp.shown_swing
        } else {
            &self.swing
        }
    }

    pub(in crate::game) fn pvp_show_swing(&mut self, hand: Hand, animation: SwingAnimation) {
        let ported = self.settings.extras.pvp.ported;
        if !ported.fakes_swing() || self.lan_acting.is_some() {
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
        if ported.use_swing != 0
            && self.left
            && self.screen == Screen::Playing
            && self.used_hand() == Some(Hand::Main)
            && !self.entity_targeted()
            && self.pick().is_some()
        {
            self.pvp_show_swing(Hand::Main, SwingAnimation::DEFAULT);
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
                let whole = swing_parts(true, true, left, arm(left, 0.2), attack, rest);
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
