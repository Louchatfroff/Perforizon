use super::Opt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Assist {
    pub hit_prediction: bool,
    pub prediction_sound: bool,
    pub crystal: bool,
    pub anchor: bool,
    pub elytra: bool,
    pub damage_flash: bool,
    pub countdown: bool,
    pub hitboxes: bool,
    pub hitbox_walls: bool,
    pub trails: bool,
    pub hide_explosions: bool,
    pub hide_smoke: bool,
    pub hide_potions: bool,
    pub hide_totem: bool,
    pub hide_scoreboard: bool,
    pub hide_scores: bool,
    pub hide_titles: bool,
    pub small_titles: bool,
    pub hide_boss_bars: bool,
    pub small_boss_bars: bool,
    pub tab_ping: bool,
}

pub(super) const KEYS: [(Opt, &str); 21] = [
    (Opt::HitPrediction, "hitPrediction"),
    (Opt::PredictionSound, "hitPredictionSound"),
    (Opt::CrystalOptimizer, "crystalOptimizer"),
    (Opt::AnchorOptimizer, "anchorOptimizer"),
    (Opt::ElytraOptimizer, "elytraOptimizer"),
    (Opt::DamageFlash, "damageFlash"),
    (Opt::ExplosionCountdown, "explosionCountdown"),
    (Opt::Hitboxes, "hitboxes"),
    (Opt::HitboxWalls, "hitboxBehindWalls"),
    (Opt::Trails, "projectileTrails"),
    (Opt::HideExplosions, "hideExplosionParticles"),
    (Opt::HideSmoke, "hideSmokeParticles"),
    (Opt::HidePotions, "hidePotionParticles"),
    (Opt::HideTotem, "hideTotem"),
    (Opt::HideScoreboard, "hideScoreboard"),
    (Opt::HideScores, "hideScoreboardNumbers"),
    (Opt::HideTitles, "hideTitles"),
    (Opt::SmallTitles, "smallTitles"),
    (Opt::HideBossBars, "hideBossBars"),
    (Opt::SmallBossBars, "smallBossBars"),
    (Opt::TabPing, "tabPing"),
];

impl Assist {
    pub fn get_mut(&mut self, opt: Opt) -> Option<&mut bool> {
        Some(match opt {
            Opt::HitPrediction => &mut self.hit_prediction,
            Opt::PredictionSound => &mut self.prediction_sound,
            Opt::CrystalOptimizer => &mut self.crystal,
            Opt::AnchorOptimizer => &mut self.anchor,
            Opt::ElytraOptimizer => &mut self.elytra,
            Opt::DamageFlash => &mut self.damage_flash,
            Opt::ExplosionCountdown => &mut self.countdown,
            Opt::Hitboxes => &mut self.hitboxes,
            Opt::HitboxWalls => &mut self.hitbox_walls,
            Opt::Trails => &mut self.trails,
            Opt::HideExplosions => &mut self.hide_explosions,
            Opt::HideSmoke => &mut self.hide_smoke,
            Opt::HidePotions => &mut self.hide_potions,
            Opt::HideTotem => &mut self.hide_totem,
            Opt::HideScoreboard => &mut self.hide_scoreboard,
            Opt::HideScores => &mut self.hide_scores,
            Opt::HideTitles => &mut self.hide_titles,
            Opt::SmallTitles => &mut self.small_titles,
            Opt::HideBossBars => &mut self.hide_boss_bars,
            Opt::SmallBossBars => &mut self.small_boss_bars,
            Opt::TabPing => &mut self.tab_ping,
            _ => return None,
        })
    }

    pub fn get(mut self, opt: Opt) -> Option<bool> {
        self.get_mut(opt).map(|v| *v)
    }
}

pub fn ping_colour(ms: i32) -> u32 {
    match ms {
        ..150 => 0xFF55_FF55,
        150..300 => 0xFFFF_FF55,
        _ => 0xFFFF_5555,
    }
}

pub fn toggle_status(
    sprint_toggle: bool,
    sprint_down: bool,
    sneak_toggle: bool,
    sneak_down: bool,
    sprinting: bool,
    sneaking: bool,
) -> [Option<&'static str>; 2] {
    let sneak = if sneak_toggle && sneak_down {
        Some("sneak_toggled")
    } else if sneaking && !sneak_toggle {
        Some("sneak_held")
    } else {
        None
    };
    let sprint = if sprint_toggle && sprint_down {
        Some("sprint_toggled")
    } else if sprinting && !sprint_toggle {
        Some("sprint_held")
    } else {
        None
    };
    [sneak, sprint]
}

pub struct View {
    forward: [f64; 3],
    right: [f64; 3],
    up: [f64; 3],
    tan_half_fov: f64,
    aspect: f64,
    width: f32,
    height: f32,
}

impl View {
    pub fn looking(forward: [f64; 3], fov_degrees: f32, width: f32, height: f32) -> Self {
        let f = glam::DVec3::from(forward);
        let right = f.cross(glam::DVec3::Y).normalize_or_zero();
        Self {
            forward,
            right: right.into(),
            up: right.cross(f).normalize_or_zero().into(),
            tan_half_fov: (f64::from(fov_degrees).to_radians() / 2.0).tan(),
            aspect: f64::from(width / height.max(1.0)),
            width,
            height,
        }
    }

    pub fn project(&self, rel: [f64; 3]) -> Option<(f32, f32)> {
        let dot = |a: [f64; 3]| a[0] * rel[0] + a[1] * rel[1] + a[2] * rel[2];
        let depth = dot(self.forward);
        if depth < 0.1 {
            return None;
        }
        let x = dot(self.right) / (depth * self.tan_half_fov * self.aspect);
        let y = dot(self.up) / (depth * self.tan_half_fov);
        if x.abs() > 1.2 || y.abs() > 1.2 {
            return None;
        }
        Some((
            ((x + 1.0) / 2.0) as f32 * self.width,
            ((1.0 - y) / 2.0) as f32 * self.height,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrailKind {
    Arrow,
    Pearl,
    Potion,
}

pub struct Trail {
    pub key: u64,
    pub kind: TrailKind,
    pub points: Vec<([f64; 3], f64)>,
}

#[derive(Default)]
pub struct Trails {
    pub list: Vec<Trail>,
    next_key: u64,
}

const UNTRACKED: u64 = 1 << 40;
const MATCH_DISTANCE: f64 = 3.0;
const MATCH_GAP: f64 = 0.2;

impl Trails {
    pub fn feed(&mut self, key: u64, kind: TrailKind, at: [f64; 3], now: f64) {
        match self.list.iter_mut().find(|t| t.key == key) {
            Some(t) => t.points.push((at, now)),
            None => self.list.push(Trail {
                key,
                kind,
                points: vec![(at, now)],
            }),
        }
    }

    pub fn feed_untracked(&mut self, kind: TrailKind, at: [f64; 3], now: f64) {
        let best = self
            .list
            .iter()
            .filter(|t| t.key >= UNTRACKED && t.kind == kind)
            .filter_map(|t| {
                let (p, seen) = t.points.last()?;
                let d = glam::DVec3::from(*p).distance(at.into());
                (*seen < now && now - *seen <= MATCH_GAP && d <= MATCH_DISTANCE)
                    .then_some((t.key, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(key, _)| key);
        let key = best.unwrap_or_else(|| {
            self.next_key += 1;
            UNTRACKED + self.next_key
        });
        self.feed(key, kind, at, now);
    }

    pub fn prune(&mut self, now: f64, seconds: f64) {
        for t in &mut self.list {
            t.points.retain(|(_, at)| now - *at <= seconds);
        }
        self.list.retain(|t| !t.points.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_status_prefers_toggled_over_held() {
        assert_eq!(
            toggle_status(false, true, true, true, true, true),
            [Some("sneak_toggled"), Some("sprint_held")]
        );
        assert_eq!(
            toggle_status(true, false, true, false, true, true),
            [None, None]
        );
    }

    #[test]
    fn projection_centres_what_is_straight_ahead() {
        let view = View::looking([0.0, 0.0, 1.0], 70.0, 400.0, 200.0);
        let (x, y) = view.project([0.0, 0.0, 10.0]).unwrap();
        assert!((x - 200.0).abs() < 1e-3 && (y - 100.0).abs() < 1e-3);
        assert!(view.project([0.0, 0.0, -5.0]).is_none());
        assert!(view.project([0.0, 1.0, 10.0]).unwrap().1 < 100.0);
        assert!(view.project([-1.0, 0.0, 10.0]).unwrap().0 > 200.0);
    }

    #[test]
    fn trails_follow_untracked_projectiles_and_expire() {
        let mut trails = Trails::default();
        trails.feed_untracked(TrailKind::Potion, [0.0, 0.0, 0.0], 0.0);
        trails.feed_untracked(TrailKind::Potion, [0.0, 0.5, 0.0], 0.05);
        trails.feed_untracked(TrailKind::Potion, [50.0, 0.0, 0.0], 0.05);
        assert_eq!(trails.list.len(), 2);
        trails.prune(2.02, 2.0);
        assert_eq!(trails.list.len(), 2);
        assert_eq!(trails.list[0].points.len(), 1);
        trails.prune(5.0, 2.0);
        assert!(trails.list.is_empty());
    }
}
