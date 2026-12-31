use super::{Opt, Pvp};

const RISKS: [(Opt, &str); 5] = [
    (Opt::HitboxWalls, "horizon.pvp.risk.hitbox_walls"),
    (Opt::HidePlants, "horizon.pvp.risk.hide_plants"),
    (Opt::FireHeight, "horizon.pvp.risk.fire_height"),
    (Opt::CrystalOptimizer, "horizon.pvp.risk.crystal_optimizer"),
    (Opt::AnchorOptimizer, "horizon.pvp.risk.anchor_optimizer"),
];
const LOW_FIRE: i16 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Risks([i16; RISKS.len()]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    pub opt: Opt,
    value: i16,
}

fn is_on(opt: Opt, value: i16) -> bool {
    match opt {
        Opt::FireHeight => value < LOW_FIRE,
        _ => value != 0,
    }
}



impl Opt {
    pub fn risky(self) -> bool {
        RISKS.iter().any(|(opt, _)| *opt == self)
    }

    pub fn risk_text(self) -> Option<String> {
        let (_, key) = RISKS.iter().find(|(opt, _)| *opt == self)?;
        let rules = crate::lang::get("horizon.pvp.risk.rules");
        Some(format!("{}\n{rules}", crate::lang::get(key)))
    }
}



impl Pvp {
    fn risk_value(&self, opt: Opt) -> i16 {
        self.assist
            .get(opt)
            .map_or_else(|| self.ported.get(opt), i16::from)
    }

    fn set_risk(&mut self, opt: Opt, value: i16) {
        if let Some(on) = self.assist.get_mut(opt) {
            *on = value != 0;
        } else if let Some(slot) = self.ported.slot(opt) {
            *slot = value;
        }
    }

    pub fn risks(&self) -> Risks {
        Risks(RISKS.map(|(opt, _)| self.risk_value(opt)))
    }

    pub fn hold_risks(&mut self, before: Risks) -> Vec<Asked> {
        let mut asked = Vec::new();
        for ((opt, _), old) in RISKS.into_iter().zip(before.0) {
            let value = self.risk_value(opt);
            if is_on(opt, value) && !is_on(opt, old) {
                self.set_risk(opt, old);
                asked.push(Asked { opt, value });
            }
        }
        asked
    }

    pub fn accept_risk(&mut self, asked: Asked) {
        self.set_risk(asked.opt, asked.value);
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_risk_waits_for_a_yes_and_turning_it_off_does_not() {
        for (opt, _) in RISKS {
            let mut p = Pvp::default();
            let before = p.risks();
            opt.cycle(&mut p, false);
            let asked = p.hold_risks(before);
            assert_eq!(asked.len(), 1, "{opt:?}");
            assert_eq!(p, Pvp::default(), "{opt:?}");
            p.accept_risk(asked[0]);
            assert_ne!(p, Pvp::default(), "{opt:?}");
            let before = p.risks();
            opt.cycle(&mut p, true);
            assert!(p.hold_risks(before).is_empty(), "{opt:?}");
        }
    }

    #[test]
    fn fire_asks_only_when_it_goes_below_half() {
        let mut p = Pvp::default();
        assert!(p.parse_line("fireHeight", "55"));
        let before = p.risks();
        Opt::FireHeight.cycle(&mut p, true);
        assert!(p.hold_risks(before).is_empty());
        let before = p.risks();
        Opt::FireHeight.cycle(&mut p, true);
        assert_eq!(p.hold_risks(before).len(), 1);
        assert_eq!(p.risks(), before);
    }

    #[test]
    fn each_risk_has_its_english_text() {
        let en = crate::lang::Language::load(&[], "en_us");
        for (_, key) in RISKS {
            assert!(en.get(key).is_some(), "{key}");
        }
    }
}
