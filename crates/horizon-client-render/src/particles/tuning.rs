// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) Polyfrost

use super::{Behaviour, Particle, ParticleEngine};
use horizon_client_core::particle_type::ParticleType;
use horizon_core::random::RandomSource;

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



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tune {
    pub amount: f32,
    pub scale: f32,
    pub colour: Option<[f32; 3]>,
    pub fade_start: f32,
}
impl Tune {
    pub const NEUTRAL: Self = Self {
        amount: 1.0,
        scale: 1.0,
        colour: None,
        fade_start: 1.0,
    };

    pub(super) fn fade(&self, p: &Particle, partial: f32) -> f32 {
        if self.fade_start >= 1.0 || matches!(p.ty, ParticleType::Firework | ParticleType::Flash) {
            return 1.0;
        }
        let life = (p.age as f32 + partial) / p.lifetime.max(1) as f32;
        1.0 - ((life - self.fade_start) / (1.0 - self.fade_start)).clamp(0.0, 1.0)
    }
}



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub families: [Tune; 6],
    pub shield: f32,
    pub full_bright: bool,
    pub replace_colour: bool,
}
impl Tuning {
    pub const NEUTRAL: Self = Self {
        families: [Tune::NEUTRAL; 6],
        shield: 0.0,
        full_bright: false,
        replace_colour: false,
    };

    pub fn of(&self, ty: ParticleType) -> &Tune {
        &self.families[Family::of(ty) as usize]
    }

    pub(super) fn drawn(&self, p: &Particle) -> Option<&Tune> {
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
            None => rgb,
            Some(colour) if self.replace_colour => colour,
            Some(colour) => std::array::from_fn(|i| rgb[i] * colour[i]),
        }
    }

    pub(super) fn bright(&self, ty: ParticleType) -> bool {
        self.full_bright && Family::of(ty) != Family::Blocks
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
}
