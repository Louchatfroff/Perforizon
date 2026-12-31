// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) Polyfrost
// https://github.com/Polyfrost/OverflowParticles
// Commit 6a60cf1537368d935967e954e0a7488e74e3903f
// Sources: client/OverflowParticlesEventHandler.kt, client/event/AttackEntityEvent.kt,
// mixin/client/event/Mixin_AttackEntityEvent.java

use super::{Game, render_tick::mob_tracking_body};
use horizon_client::particles::{ParticleOptions, ParticleType, TrackingTarget};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

const ANSWER_WINDOW: Duration = Duration::from_secs(1);
const HURT_BEFORE: i16 = 1;
const REAL_DAMAGE: i16 = 2;

#[derive(Default)]
pub(in crate::game) struct HitEffects {
    hurt: HashSet<i32>,
    waiting: Option<(i32, [bool; 2], Instant)>,
}

fn missing(always: [bool; 2], critical: bool, enchanted: bool) -> [bool; 2] {
    [always[0] && !critical, always[1] && !enchanted]
}

impl Game<'_> {
    fn always_hit_effects(&self) -> [bool; 2] {
        let ported = &self.settings.extras.pvp.ported;
        [ported.always_critical != 0, ported.always_enchanted != 0]
    }

    pub(in crate::game) fn pvp_hit_effects(&mut self, id: i32) {
        let always = self.always_hit_effects();
        if always == [false; 2] {
            return;
        }
        let speed = self.main_hand_attack_speed();
        let critical = self.critical_attack(self.hand_strength.scale(0.5, speed));
        let enchanted = self
            .held()
            .is_some_and(|stack| stack.has_any_enchantments());
        let shown = missing(always, critical, enchanted);
        let on = self.settings.extras.pvp.ported.hit_effects_on;
        if on == REAL_DAMAGE || (on == HURT_BEFORE && !self.pvp.hit_effects.hurt.contains(&id)) {
            self.pvp.hit_effects.waiting = Some((id, shown, Instant::now()));
        } else {
            self.emit_hit_effects(id, shown);
        }
    }

    pub(in crate::game) fn pvp_hit_confirmed(&mut self, id: i32) {
        if self.always_hit_effects() == [false; 2] {
            return;
        }
        self.pvp.hit_effects.hurt.insert(id);
        if let Some((_, shown, at)) = self
            .pvp
            .hit_effects
            .waiting
            .take_if(|(waiting, ..)| *waiting == id)
            && at.elapsed() < ANSWER_WINDOW
        {
            self.emit_hit_effects(id, shown);
        }
    }

    fn emit_hit_effects(&mut self, id: i32, shown: [bool; 2]) {
        let Some(mob) = self
            .mobs
            .iter()
            .find(|mob| mob.id as i32 == id && mob.alive())
        else {
            return;
        };
        let body = mob_tracking_body(mob);
        for (shown, ty) in shown
            .into_iter()
            .zip([ParticleType::Crit, ParticleType::EnchantedHit])
        {
            if shown {
                self.particles.tracking_emitter(
                    ParticleOptions::simple(ty),
                    TrackingTarget::Entity(id),
                    body,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_that_shows_its_own_particles_gets_no_second_set() {
        assert_eq!(missing([false; 2], false, false), [false; 2]);
        assert_eq!(missing([true; 2], false, false), [true; 2]);
        assert_eq!(missing([true; 2], true, false), [false, true]);
        assert_eq!(missing([true; 2], false, true), [true, false]);
    }
}
