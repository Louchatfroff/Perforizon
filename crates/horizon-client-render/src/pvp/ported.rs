use super::{Colour, Opt, step};
use horizon_hooks::look::{Border, Look, World};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Switch,
    Colour,
    Number {
        lo: i16,
        hi: i16,
        by: i16,
        at: i16,
        unit: &'static str,
    },
}
impl Kind {
    const fn start(self) -> i16 {
        match self {
            Kind::Switch | Kind::Colour => 0,
            Kind::Number { at, .. } => at,
        }
    }
}
const fn number(lo: i16, hi: i16, by: i16, at: i16, unit: &'static str) -> Kind {
    Kind::Number {
        lo,
        hi,
        by,
        at,
        unit,
    }
}
const fn percent(lo: i16, hi: i16, by: i16) -> Kind {
    number(lo, hi, by, 100, "%")
}



macro_rules! ported {
    ($($field:ident, $opt:ident, $key:literal, $kind:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct Ported { $(pub $field: i16),* }
        const TABLE: &[(Opt, &str, Kind)] = &[$((Opt::$opt, $key, $kind)),*];
        const VANILLA: Ported = Ported { $($field: $kind.start()),* };
        impl Ported {
            fn slot(&mut self, opt: Opt) -> Option<&mut i16> {
                Some(match opt {
                    $(Opt::$opt => &mut self.$field,)*
                    _ => return None,
                })
            }
        }
        pub(super) fn kind(opt: Opt) -> Option<Kind> {
            Some(match opt {
                $(Opt::$opt => $kind,)*
                _ => return None,
            })
        }
    };
}
ported! {
    hide_lightning, HideLightning, "hideLightning", Kind::Switch;
    lightning_colour, LightningColour, "lightningColour", Kind::Colour;
    hide_fishing_line, HideFishingLine, "hideFishingLine", Kind::Switch;
    fishing_line_colour, FishingLineColour, "fishingLineColour", Kind::Colour;
    fishing_line_width, FishingLineWidth, "fishingLineWidth", percent(10, 500, 10);
    hide_bobber, HideBobber, "hideBobber", Kind::Switch;
    bobber_colour, BobberColour, "bobberColour", Kind::Colour;
    hide_hooked_bobber, HideHookedBobber, "hideHookedBobber", Kind::Switch;
    border_still_colour, BorderStillColour, "borderStillColour", Kind::Colour;
    border_still_opacity, BorderStillOpacity, "borderStillOpacity", percent(0, 100, 10);
    border_growing_colour, BorderGrowingColour, "borderGrowingColour", Kind::Colour;
    border_growing_opacity, BorderGrowingOpacity, "borderGrowingOpacity", percent(0, 100, 10);
    border_shrinking_colour, BorderShrinkingColour, "borderShrinkingColour", Kind::Colour;
    border_shrinking_opacity, BorderShrinkingOpacity, "borderShrinkingOpacity", percent(0, 100, 10);
}
impl Default for Ported {
    fn default() -> Self {
        VANILLA
    }
}



pub(super) const ROWS: &[(&str, &[Opt])] = &[
    (
        "horizon.pvp.header.world",
        &[
            Opt::HideLightning,
            Opt::LightningColour,
            Opt::HideFishingLine,
            Opt::FishingLineColour,
            Opt::FishingLineWidth,
            Opt::HideBobber,
            Opt::BobberColour,
            Opt::HideHookedBobber,
            Opt::BorderStillColour,
            Opt::BorderStillOpacity,
            Opt::BorderGrowingColour,
            Opt::BorderGrowingOpacity,
            Opt::BorderShrinkingColour,
            Opt::BorderShrinkingOpacity,
        ],
    ),
];



fn colour(v: i16) -> Option<Colour> {
    match v {
        1.. => Colour::ALL.get(v as usize).copied(),
        _ => None,
    }
}
fn argb(v: i16) -> Option<u32> {
    colour(v).map(Colour::argb)
}
fn share(v: i16) -> f32 {
    f32::from(v) / 100.0
}



impl Ported {
    fn get(mut self, opt: Opt) -> i16 {
        self.slot(opt).map_or(0, |v| *v)
    }

    pub(super) fn parse(&mut self, key: &str, value: &str) -> bool {
        let Some(&(opt, _, kind)) = TABLE.iter().find(|(_, k, _)| *k == key) else {
            return false;
        };
        let read = match (kind, value) {
            (Kind::Switch, "true") => Some(1),
            (Kind::Switch, "false") | (Kind::Colour, "off") => Some(0),
            (Kind::Switch, _) => None,
            (Kind::Colour, v) => Colour::ALL[1..]
                .iter()
                .position(|c| c.name() == v)
                .map(|i| i as i16 + 1),
            (Kind::Number { lo, hi, .. }, v) => v.parse::<i16>().ok().map(|v| v.clamp(lo, hi)),
        };
        if let (Some(v), Some(slot)) = (read, self.slot(opt)) {
            *slot = v;
        }
        true
    }

    pub(super) fn serialize(&self, out: &mut String) {
        use std::fmt::Write;
        for &(opt, key, kind) in TABLE {
            let v = self.get(opt);
            let _ = match kind {
                Kind::Switch => writeln!(out, "{key}:{}", v != 0),
                Kind::Colour => writeln!(out, "{key}:{}", colour(v).map_or("off", Colour::name)),
                Kind::Number { .. } => writeln!(out, "{key}:{v}"),
            };
        }
    }

    pub(super) fn switch(&self, opt: Opt) -> Option<bool> {
        (kind(opt) == Some(Kind::Switch)).then(|| self.get(opt) != 0)
    }

    pub(super) fn value(&self, opt: Opt) -> Option<String> {
        let v = self.get(opt);
        match kind(opt)? {
            Kind::Switch => None,
            Kind::Colour => {
                Some(colour(v).map_or_else(|| crate::lang::get_or("Off", "Off"), Colour::label))
            }
            Kind::Number { unit, .. } => Some(format!("{v}{unit}")),
        }
    }

    pub(super) fn cycle(&mut self, opt: Opt, back: bool) -> bool {
        let (Some(kind), Some(slot)) = (kind(opt), self.slot(opt)) else {
            return false;
        };
        *slot = match kind {
            Kind::Switch => i16::from(*slot == 0),
            Kind::Colour => {
                let all: [i16; Colour::ALL.len()] = std::array::from_fn(|i| i as i16);
                step(&all, *slot, back)
            }
            Kind::Number { lo, hi, by, .. } => match back {
                false if *slot >= hi => lo,
                false => (*slot + by).min(hi),
                true if *slot <= lo => hi,
                true => (*slot - by).max(lo),
            },
        };
        true
    }

    pub(super) fn apply(&self, look: &mut Look) {
        if *self == VANILLA {
            let vanilla = Look::default();
            look.world = vanilla.world;
            return;
        }
        look.world = self.world();
    }

    fn world(&self) -> World {
        let border = |colour, opacity| Border {
            colour: argb(colour),
            opacity: share(opacity),
        };
        let mut w = World::default();
        w.hide_lightning = self.hide_lightning != 0;
        w.lightning = argb(self.lightning_colour);
        w.hide_fishing_line = self.hide_fishing_line != 0;
        w.fishing_line = argb(self.fishing_line_colour);
        w.fishing_line_width = share(self.fishing_line_width);
        w.hide_bobber = self.hide_bobber != 0;
        w.bobber = argb(self.bobber_colour);
        w.hide_hooked_bobber = self.hide_hooked_bobber != 0;
        w.border_still = border(self.border_still_colour, self.border_still_opacity);
        w.border_growing = border(self.border_growing_colour, self.border_growing_opacity);
        w.border_shrinking = border(self.border_shrinking_colour, self.border_shrinking_opacity);
        w
    }
}
