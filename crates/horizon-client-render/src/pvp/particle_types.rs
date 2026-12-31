// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) Polyfrost
// https://github.com/Polyfrost/OverflowParticles
// Commit 6a60cf1537368d935967e954e0a7488e74e3903f
// Sources: client/config/ParticleConfig.kt, client/config/PerParticleConfigManager.kt,
// client/utils/ParticleBlend.kt, client/particles/VanillaParticles.kt

use super::{Opt, ported};
use crate::particles::tuning::{Blend, Family, Tune, TypeTunes};
use horizon_client_core::particle_type::ParticleType;
use ported::{Kind, percent, rgb, share};
use std::sync::Arc;

const FIELDS: usize = 8;
type Style = [i16; FIELDS];

const REPLACES: &[(&str, &str)] = &[
    ("colour_group", "As its group"),
    ("colour_tint", "Tint"),
    ("colour_replace", "Replace"),
];
const BLENDS: &[(&str, &str)] = &[
    ("blend_normal", "Normal"),
    ("blend_additive", "Additive"),
    ("blend_multiply", "Multiply"),
    ("blend_screen", "Screen"),
    ("blend_invert", "Invert"),
    ("blend_subtract", "Subtract"),
    ("blend_darken", "Darken"),
    ("blend_lighten", "Lighten"),
];
const TABLE: [(Opt, Kind); FIELDS] = [
    (Opt::TypeHide, Kind::Switch),
    (Opt::TypeAmount, percent(0, 1000, 50)),
    (Opt::TypeSize, percent(50, 500, 25)),
    (Opt::TypeColour, Kind::Colour),
    (Opt::TypeReplace, Kind::Choice(REPLACES)),
    (Opt::TypeOpacity, percent(10, 100, 10)),
    (Opt::TypeBlend, Kind::Choice(BLENDS)),
    (Opt::TypeFade, percent(0, 100, 10)),
];
const PLAIN: Style = [0, 100, 100, 0, 0, 100, 0, 100];
pub(super) const ROWS: &[Opt] = &[
    Opt::TypePicked,
    Opt::TypeHide,
    Opt::TypeAmount,
    Opt::TypeSize,
    Opt::TypeColour,
    Opt::TypeReplace,
    Opt::TypeOpacity,
    Opt::TypeBlend,
    Opt::TypeFade,
];

fn field(opt: Opt) -> Option<usize> {
    TABLE.iter().position(|&(o, _)| o == opt)
}

pub(super) fn has(opt: Opt) -> bool {
    opt == Opt::TypePicked || field(opt).is_some()
}

#[cfg(test)]
pub(super) fn kind(opt: Opt) -> Option<Kind> {
    field(opt).map(|at| TABLE[at].1)
}

fn kind_for(ty: ParticleType, at: usize) -> Kind {
    let (opt, kind) = TABLE[at];
    if Family::of(ty) != Family::Blocks {
        return kind;
    }
    match opt {
        Opt::TypeAmount => percent(0, 100, 10),
        Opt::TypeSize => percent(50, 100, 10),
        Opt::TypeBlend => Kind::Choice(&BLENDS[..1]),
        _ => kind,
    }
}

fn tune(style: &Style) -> Tune {
    let [hide, amount, size, colour, replace, opacity, blend, fade] = *style;
    Tune {
        amount: if hide != 0 { 0.0 } else { share(amount) },
        scale: share(size),
        colour: rgb(colour),
        opacity: share(opacity),
        replace: match replace {
            0 => None,
            v => Some(v == 2),
        },
        blend: Blend::ALL[blend as usize],
        fade_start: share(fade),
    }
}



#[derive(Clone, Debug, PartialEq)]
pub struct ParticleTypes {
    picked: ParticleType,
    styles: Vec<(ParticleType, Style)>,
    pub(super) tunes: Option<Arc<TypeTunes>>,
}
impl Default for ParticleTypes {
    fn default() -> Self {
        Self {
            picked: ParticleType::Crit,
            styles: Vec::new(),
            tunes: None,
        }
    }
}
impl ParticleTypes {
    fn style(&self, ty: ParticleType) -> Style {
        self.styles
            .iter()
            .find(|(t, _)| *t == ty)
            .map_or(PLAIN, |(_, style)| *style)
    }

    fn set(&mut self, ty: ParticleType, style: Style) {
        self.styles.retain(|(t, _)| *t != ty);
        if style != PLAIN {
            self.styles.push((ty, style));
            self.styles.sort_unstable_by_key(|(t, _)| *t as usize);
        }
        self.tunes = (!self.styles.is_empty()).then(|| {
            let mut tunes = vec![None; ParticleType::ALL.len()];
            for (ty, style) in &self.styles {
                tunes[*ty as usize] = Some(tune(style));
            }
            tunes.into()
        });
    }

    pub(super) fn parse(&mut self, key: &str, value: &str) -> bool {
        match key {
            "particleType" => {
                if let Some(ty) = ParticleType::from_name(value) {
                    self.picked = ty;
                }
            }
            "particleStyle" => {
                let mut parts = value.split(',');
                let Some(ty) = parts.next().and_then(ParticleType::from_name) else {
                    return true;
                };
                let mut style = PLAIN;
                for (at, (slot, text)) in style.iter_mut().zip(parts).enumerate() {
                    if let Some(v) = kind_for(ty, at).read(text) {
                        *slot = v;
                    }
                }
                self.set(ty, style);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn serialize(&self, out: &mut String) {
        out.push_str("particleType:");
        out.push_str(self.picked.name());
        out.push('\n');
        for (ty, style) in &self.styles {
            out.push_str("particleStyle:");
            out.push_str(ty.name());
            for (v, (_, kind)) in style.iter().zip(TABLE) {
                out.push(',');
                out.push_str(&kind.write(*v));
            }
            out.push('\n');
        }
    }

    pub(super) fn switch(&self, opt: Opt) -> Option<bool> {
        (opt == Opt::TypeHide).then(|| self.style(self.picked)[0] != 0)
    }

    pub(super) fn value(&self, opt: Opt) -> Option<String> {
        if opt == Opt::TypePicked {
            return Some(self.picked.name().replace('_', " "));
        }
        let at = field(opt)?;
        TABLE[at].1.text(self.style(self.picked)[at])
    }

    pub(super) fn cycle(&mut self, opt: Opt, back: bool) {
        if opt == Opt::TypePicked {
            let count = ParticleType::ALL.len();
            let by = if back { count - 1 } else { 1 };
            self.picked = ParticleType::ALL[(self.picked as usize + by) % count];
            return;
        }
        if let Some(at) = field(opt) {
            let mut style = self.style(self.picked);
            style[at] = kind_for(self.picked, at).step(style[at], back);
            self.set(self.picked, style);
        }
    }
}
