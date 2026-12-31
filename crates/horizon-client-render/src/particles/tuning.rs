// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) Polyfrost
// https://github.com/Polyfrost/OverflowParticles
// Commit 6a60cf1537368d935967e954e0a7488e74e3903f
// Sources: client/ParticleShield.kt, client/GradientFade.kt, client/utils/ParticleBlend.kt,
// client/utils/ParticleSpawner.kt, client/config/ParticleConfig.kt,
// client/config/PerParticleConfigManager.kt, client/particles/VanillaParticles.kt,
// mixin/client/Mixin_CustomParticleSpawner.java, mixin/client/Mixin_ParticleFading.java,
// mixin/client/Mixin_ParticleScaling.java, mixin/client/Mixin_StaticParticleColor.java,
// mixin/client/Mixin_ApplyCustomParticleColors.java, mixin/client/Mixin_BlendParticles.java,
// mixin/client/Mixin_BlendedParticleOrder.java, mixin/client/Mixin_CleanEmitterView.java,
// mixin/client/particles/Mixin_ApplyMultiplierToArrows.java,
// mixin/client/particles/Mixin_ApplyMultiplierToEmitters.java

use super::{Behaviour, Particle, ParticleEngine, ParticleOptions};
use crate::{
    gfx::{ADDITIVE_PARTICLE_OVERLAY, BLENDED_PARTICLE_OVERLAY},
    mesher::Vertex,
};
use horizon_client_core::particle_type::ParticleType;
use horizon_core::random::{LegacyRandom, RandomSource};
use std::{cmp::Reverse, sync::Arc};

const PARTICLE_SPREAD: f64 = 0.125;
const LARGE_SPREAD: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Hits,
    Potions,
    Explosions,
    Smoke,
    Blocks,
    Other,
}
impl Family {
    pub fn of(ty: ParticleType) -> Self {
        use ParticleType as T;
        match ty {
            T::Crit | T::EnchantedHit | T::DamageIndicator | T::SweepAttack => Self::Hits,
            T::Effect
            | T::InstantEffect
            | T::EntityEffect
            | T::Witch
            | T::Infested
            | T::TrialOmen
            | T::RaidOmen => Self::Potions,
            T::Explosion
            | T::ExplosionEmitter
            | T::Poof
            | T::Gust
            | T::SmallGust
            | T::GustEmitterLarge
            | T::GustEmitterSmall
            | T::SonicBoom => Self::Explosions,
            T::Smoke
            | T::LargeSmoke
            | T::WhiteSmoke
            | T::CampfireCosySmoke
            | T::CampfireSignalSmoke => Self::Smoke,
            T::Block | T::BlockCrumble | T::DustPillar | T::FallingDust => Self::Blocks,
            _ => Self::Other,
        }
    }
}




#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Normal,
    Additive,
    Multiply,
    Screen,
    Invert,
    Subtract,
    Darken,
    Lighten,
}
impl Blend {
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::Additive,
        Self::Multiply,
        Self::Screen,
        Self::Invert,
        Self::Subtract,
        Self::Darken,
        Self::Lighten,
    ];

    pub(super) fn overlay(self) -> Option<u32> {
        match self {
            Self::Normal => None,
            Self::Additive => Some(ADDITIVE_PARTICLE_OVERLAY),
            _ => Some(BLENDED_PARTICLE_OVERLAY + self as u32 - Self::Multiply as u32),
        }
    }
}



pub type TypeTunes = [Option<Tune>];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tune {
    pub amount: f32,
    pub scale: f32,
    pub colour: Option<[f32; 3]>,
    pub opacity: f32,
    pub replace: Option<bool>,
    pub blend: Blend,
    pub fade_start: f32,
}
impl Tune {
    pub const NEUTRAL: Self = Self {
        amount: 1.0,
        scale: 1.0,
        colour: None,
        opacity: 1.0,
        replace: None,
        blend: Blend::Normal,
        fade_start: 1.0,
    };

    fn with(self, own: &Self) -> Self {
        Self {
            amount: self.amount * own.amount,
            scale: self.scale * own.scale,
            colour: own.colour.or(self.colour),
            opacity: self.opacity * own.opacity,
            replace: own.replace.or(self.replace),
            blend: own.blend,
            fade_start: if own.fade_start < 1.0 {
                own.fade_start
            } else {
                self.fade_start
            },
        }
    }

    pub(super) fn fade(&self, p: &Particle, partial: f32) -> f32 {
        if self.fade_start >= 1.0 || matches!(p.ty, ParticleType::Firework | ParticleType::Flash) {
            return 1.0;
        }
        let life = (p.age as f32 + partial) / p.lifetime.max(1) as f32;
        1.0 - ((life - self.fade_start) / (1.0 - self.fade_start)).clamp(0.0, 1.0)
    }
}




#[derive(Clone, Debug, PartialEq)]
pub struct Tuning {
    pub families: [Tune; 6],
    pub types: Option<Arc<TypeTunes>>,
    pub shield: f32,
    pub full_bright: bool,
    pub replace_colour: bool,
}
impl Tuning {
    pub const NEUTRAL: Self = Self {
        families: [Tune::NEUTRAL; 6],
        types: None,
        shield: 0.0,
        full_bright: false,
        replace_colour: false,
    };

    pub fn of(&self, ty: ParticleType) -> Tune {
        let family = Family::of(ty);
        let tune = self.families[family as usize];
        let tune = match self.types.as_deref().and_then(|t| t[ty as usize].as_ref()) {
            Some(own) => tune.with(own),
            None => tune,
        };
        if family != Family::Blocks {
            return tune;
        }
        Tune {
            amount: tune.amount.min(1.0),
            scale: tune.scale.min(1.0),
            blend: Blend::Normal,
            ..tune
        }
    }

    pub(super) fn drawn(&self, p: &Particle) -> Option<Tune> {
        (!p.untuned && p.controller.is_none() && p.polytone_type.is_none()).then(|| self.of(p.ty))
    }

    pub(super) fn shields(&self, p: &Particle, eye: [f64; 3], partial: f64) -> bool {
        if self.shield <= 0.0 || matches!(p.behaviour, Behaviour::Vibration { .. }) {
            return false;
        }
        let near: f64 = (0..3)
            .map(|i| {
                let at = p.previous[i] + (p.position[i] - p.previous[i]) * partial;
                (at - eye[i]).powi(2)
            })
            .sum();
        near < f64::from(self.shield).powi(2)
    }

    pub(super) fn colour(&self, tune: &Tune, rgb: [f32; 3]) -> [f32; 3] {
        match tune.colour {
            None if tune.blend == Blend::Invert => [1.0; 3],
            None => rgb,
            Some(colour) if tune.replace.unwrap_or(self.replace_colour) => colour,
            Some(colour) => std::array::from_fn(|i| rgb[i] * colour[i]),
        }
    }

    pub(super) fn bright(&self, tune: &Tune, ty: ParticleType) -> bool {
        tune.blend == Blend::Invert || (self.full_bright && Family::of(ty) != Family::Blocks)
    }
}

impl ParticleEngine {
    pub(super) fn thins_out(&mut self, ty: ParticleType) -> bool {
        let Some(tuning) = &self.tuning else {
            return false;
        };
        let amount = tuning.of(ty).amount;
        if amount >= 1.0 {
            return false;
        }
        if amount <= 0.0 {
            return true;
        }
        let emitter = matches!(
            ty,
            ParticleType::ExplosionEmitter
                | ParticleType::GustEmitterLarge
                | ParticleType::GustEmitterSmall
        );
        !emitter && self.tuning_random.next_float() >= amount
    }

    fn amount(&self, ty: ParticleType) -> f32 {
        self.tuning.as_ref().map_or(1.0, |t| t.of(ty).amount)
    }

    pub(super) fn copies(&self, ty: ParticleType) -> u32 {
        if self.multiplied {
            return 1;
        }
        (self.amount(ty).ceil() as u32).max(1)
    }

    pub(super) fn apart(&mut self, run: impl FnOnce(&mut Self)) {
        let seeds: [i64; 4] = std::array::from_fn(|_| self.tuning_random.next_long());
        let [random, level, spell, own] = seeds.map(LegacyRandom::new);
        let random = std::mem::replace(&mut self.random, random);
        let level = std::mem::replace(&mut self.level_random, level);
        let spell = std::mem::replace(&mut self.spell_random, spell);
        let own = std::mem::replace(&mut self.seeds, own);
        let multiplied = std::mem::replace(&mut self.multiplied, true);
        run(self);
        self.random = random;
        self.level_random = level;
        self.spell_random = spell;
        self.seeds = own;
        self.multiplied = multiplied;
    }

    pub(super) fn spread(&mut self, ty: ParticleType, p: [f64; 3]) -> [f64; 3] {
        let spread = match ty {
            ParticleType::Explosion
            | ParticleType::ExplosionEmitter
            | ParticleType::SonicBoom
            | ParticleType::Gust => LARGE_SPREAD,
            _ => PARTICLE_SPREAD,
        };
        p.map(|v| v + (self.tuning_random.next_double() * 2.0 - 1.0) * spread)
    }

    pub(super) fn create_copies(&mut self, options: &ParticleOptions, p: [f64; 3], v: [f64; 3]) {
        if options.mod_particle.is_some() {
            return;
        }
        let copies = self.copies(options.ty);
        if copies == 1 {
            return;
        }
        self.apart(|engine| {
            for _ in 1..copies {
                let at = engine.spread(options.ty, p);
                engine.create(options, at, v);
            }
        });
    }

    pub fn tries(&mut self, ty: ParticleType, count: i32, mut one: impl FnMut(&mut Self)) {
        let amount = self.amount(ty);
        if amount <= 1.0 {
            for _ in 0..count {
                one(self);
            }
            return;
        }
        let multiplied = std::mem::replace(&mut self.multiplied, true);
        for _ in 0..count {
            one(self);
        }
        let more = (count as f32 * amount) as i32 - count;
        self.apart(|engine| {
            for _ in 0..more {
                one(engine);
            }
        });
        self.multiplied = multiplied;
    }

    pub fn add_along(
        &mut self,
        options: &ParticleOptions,
        p: [f64; 3],
        v: [f64; 3],
        step: [f64; 3],
    ) {
        let copies = self.copies(options.ty);
        if copies == 1 {
            self.add(options, p, v);
            return;
        }
        let multiplied = std::mem::replace(&mut self.multiplied, true);
        self.add(options, p, v);
        self.apart(|engine| {
            for i in 1..copies {
                let t = f64::from(i) / f64::from(copies);
                engine.add(options, std::array::from_fn(|a| p[a] + step[a] * t), v);
            }
        });
        self.multiplied = multiplied;
    }
}



pub(super) fn sort_blended(additive: &mut [Vertex]) {
    let quads = additive.as_chunks_mut::<4>().0;
    let overlay = |quad: &[Vertex; 4]| quad[0].layer & 0xffff;
    if quads.iter().all(|q| overlay(q) == ADDITIVE_PARTICLE_OVERLAY) {
        return;
    }
    quads.sort_unstable_by_key(|quad| {
        let far: f32 = quad[0].pos.iter().map(|v| v * v).sum();
        (overlay(quad), Reverse(far.to_bits()))
    });
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_adds_to_its_family_and_blocks_never_grow() {
        let mut types = vec![None; ParticleType::ALL.len()];
        let own = Tune {
            amount: 3.0,
            scale: 2.0,
            blend: Blend::Screen,
            ..Tune::NEUTRAL
        };
        types[ParticleType::Crit as usize] = Some(own);
        types[ParticleType::Block as usize] = Some(own);
        let mut tuning = Tuning {
            types: Some(types.into()),
            ..Tuning::NEUTRAL
        };
        tuning.families[Family::Hits as usize].amount = 0.5;
        let crit = tuning.of(ParticleType::Crit);
        assert_eq!((crit.amount, crit.scale), (1.5, 2.0));
        assert_eq!(crit.blend, Blend::Screen);
        let block = tuning.of(ParticleType::Block);
        assert_eq!((block.amount, block.scale), (1.0, 1.0));
        assert_eq!(block.blend, Blend::Normal);
        assert_eq!(tuning.of(ParticleType::Flame), Tune::NEUTRAL);
    }
}
