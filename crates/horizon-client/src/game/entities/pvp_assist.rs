use crate::game::{Game, Screen, dragon::Crystal, view_vector};
use horizon_client::{
    hud::{HudBatch, rgba},
    pose::Pose,
    projectiles::ProjectileKind,
    pvp::{TrailKind, Trails, View, toggle_status},
};
use horizon_core::geometry::Vec3;
use std::time::{Duration, Instant};

const DUPLICATE_WINDOW: Duration = Duration::from_millis(700);
const ANSWER_MARGIN: Duration = Duration::from_millis(250);
const MAX_LATENCY: i32 = 5000;
const MIN_HIT_GAP: Duration = Duration::from_millis(475);
const CRYSTAL_RESTORE: Duration = Duration::from_millis(1500);
const FLASH_SECONDS: f32 = 0.35;
const TRAIL_SECONDS: f64 = 2.0;
const WHITE: u32 = 0xFFFF_FFFF;
const RED: u32 = 0xFFFF_3030;

struct Predicted {
    id: i32,
    at: Instant,
    refused_at: Option<Instant>,
    until: Instant,
    settled: bool,
}



#[derive(Default)]
pub(in crate::game) struct AssistState {
    damage_at: Option<Instant>,
    predicted: Vec<Predicted>,
    crystals: Vec<(Crystal, Instant)>,
    trails: Trails,
}

impl AssistState {
    pub(in crate::game) fn forget_crystal(&mut self, id: u32) {
        self.crystals.retain(|(c, _)| c.id != id);
    }
}

impl Game<'_> {
    pub(in crate::game) fn pvp_predict_hit(&mut self, id: i32, index: usize) {
        let assist = self.settings.extras.pvp.assist;
        if !assist.hit_prediction {
            return;
        }
        let now = Instant::now();
        let answer = self
            .own_latency()
            .filter(|ms| *ms > 0)
            .map(|ms| Duration::from_millis(ms.min(MAX_LATENCY) as u64) + ANSWER_MARGIN);
        let predicted = &mut self.pvp.assist.predicted;
        predicted.retain(|p| now < p.until);
        let Some(mob) = self.mobs.get(index) else {
            return;
        };
        if !mob.alive()
            || mob.hurt_time > 0
            || predicted.iter().any(|p| now - p.at < MIN_HIT_GAP)
        {
            return;
        }
        predicted.push(Predicted {
            id,
            at: now,
            refused_at: answer.map(|wait| now + wait),
            until: now + answer.map_or(DUPLICATE_WINDOW, |wait| wait.max(DUPLICATE_WINDOW)),
            settled: false,
        });
        let feet = [mob.position.x, mob.position.y, mob.position.z];
        let (width, height) = (mob.kind.width, mob.kind.height);
        let player = mob.kind.id == "minecraft:player";
        let sprinting = self.player.as_ref().is_some_and(|p| p.sprinting);
        let speed = self.main_hand_attack_speed();
        let strength = self.hand_strength.scale(0.5, speed);
        let strong = strength > 0.9;
        if let Some(mob) = self.mobs.get_mut(index) {
            mob.hurt_time = 10;
            mob.limb_speed = 1.5;
        }
        let crit = self.critical_attack(strength);
        if assist.prediction_sound {
            let sound = match (strong, crit, sprinting) {
                (_, true, _) => "minecraft:entity.player.attack.crit",
                (true, _, true) => "minecraft:entity.player.attack.knockback",
                (true, _, false) => "minecraft:entity.player.attack.strong",
                _ => "minecraft:entity.player.attack.weak",
            };
            if !self.sound_muted(sound) {
                self.audio.play(sound, Some(feet), 1.0, 1.0);
            }
        }
        if crit && !player {
            self.critical_hit(None, id, feet, width, height, false);
        }
    }

    pub(in crate::game) fn pvp_swallows_hurt(&mut self, id: i32) -> bool {
        let now = Instant::now();
        let mut predicted = self.pvp.assist.predicted.iter_mut();
        let Some(p) = predicted.find(|p| p.id == id && !p.settled && now < p.until) else {
            return false;
        };
        p.settled = true;
        true
    }

    fn pvp_correct_refused_hits(&mut self) {
        let now = Instant::now();
        for p in &mut self.pvp.assist.predicted {
            if p.settled
                || now - p.at >= MIN_HIT_GAP
                || p.refused_at.is_none_or(|at| now < at)
            {
                continue;
            }
            p.settled = true;
            if let Some(mob) = self.mob_index.get_mut(&mut self.mobs, p.id as u32) {
                mob.hurt_time = 0;
            }
        }
    }

    pub(super) fn pvp_swallows_sound(&self, name: &str) -> bool {
        self.settings.extras.pvp.assist.prediction_sound
            && name.starts_with("minecraft:entity.player.attack.")
            && name != "minecraft:entity.player.attack.nodamage"
            && self
                .pvp
                .assist
                .predicted
                .iter()
                .any(|p| Instant::now() < p.until)
    }

    pub(super) fn pvp_note_own_hurt(&mut self) {
        self.pvp.assist.damage_at = Some(Instant::now());
    }

    pub(in crate::game) fn pvp_crystal_struck(&mut self, id: i32) {
        if !self.settings.extras.pvp.assist.crystal {
            return;
        }
        if let Some(i) = self.crystals.iter().position(|c| c.id == id as u32) {
            let crystal = self.crystals.remove(i);
            self.pvp
                .assist
                .crystals
                .push((crystal, Instant::now() + CRYSTAL_RESTORE));
        }
    }

    pub(in crate::game) fn pvp_anchor_ghost(&mut self, pos: [i32; 3], seq: i32) -> bool {
        if !self.settings.extras.pvp.assist.anchor
            || self.anchor_works_at(pos)
            || self.has_singleplayer_server()
        {
            return false;
        }
        let state = self.world.block(pos[0], pos[1], pos[2]);
        let glowstone = |s: Option<&horizon_client::items::ItemStack>| {
            s.is_some_and(|s| &*s.item == "minecraft:glowstone")
        };
        if !self.is_anchor(state)
            || self.anchor_charges(state) < 1
            || self.remote_shift_down()
            || glowstone(self.held())
            || glowstone(self.offhand.as_ref())
        {
            return false;
        }
        let block = horizon_core::position::BlockPos::new(pos[0], pos[1], pos[2]);
        self.predict_blocks(
            &vec![(block, horizon_world::registry::BlockStateId(0))],
            seq,
        );
        true
    }

    pub(in crate::game) fn pvp_tick(&mut self) {
        let assist = self.settings.extras.pvp.assist;
        if assist.elytra
            && self.player.as_ref().is_some_and(|p| p.fall_flying)
            && !self.glider_worn()
            && let Some(p) = self.player.as_mut()
        {
            p.fall_flying = false;
        }
        self.pvp_correct_refused_hits();
        let now = Instant::now();
        if !self.pvp.assist.crystals.is_empty() {
            let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pvp.assist.crystals)
                .into_iter()
                .partition(|(_, until)| *until <= now);
            self.pvp.assist.crystals = waiting;
            self.crystals.extend(due.into_iter().map(|(c, _)| c));
        }
        if !assist.trails {
            self.pvp.assist.trails.list.clear();
            return;
        }
        let now = self.started.elapsed().as_secs_f64();
        let thrown = self.potions.thrown_entities();
        let trails = &mut self.pvp.assist.trails;
        for p in self.creatures.projectiles.iter().filter(|p| !p.stuck) {
            let kind = match p.kind {
                ProjectileKind::Arrow { .. } => TrailKind::Arrow,
                ProjectileKind::EnderPearl => TrailKind::Pearl,
                ProjectileKind::Potion { .. } => TrailKind::Potion,
                _ => continue,
            };
            let at = [p.position.x, p.position.y, p.position.z];
            match p.id {
                0 => trails.feed_untracked(kind, at, now),
                id => trails.feed(u64::from(id), kind, at, now),
            }
        }
        for (_, at, _) in thrown {
            trails.feed_untracked(TrailKind::Potion, [at.x, at.y, at.z], now);
        }
        trails.prune(now, TRAIL_SECONDS);
    }

    pub(in crate::game) fn pvp_gizmos(&self, alpha: f32, g: &mut horizon_client::gizmos::Gizmos) {
        let assist = self.settings.extras.pvp.assist;
        let lerp = |a: f64, b: f64| a + f64::from(alpha) * (b - a);
        if assist.hitboxes {
            let mut cuboid = |min, max, colour| {
                if assist.hitbox_walls {
                    g.cuboid_on_top(min, max, colour, 2.0);
                } else {
                    g.cuboid(min, max, colour, 2.0);
                }
            };
            let aimed = self.mob_hit().map(|(i, ..)| i);
            for (i, m) in self.mobs.iter().enumerate() {
                if m.removed || m.invisible {
                    continue;
                }
                let [x, y, z] = [
                    lerp(m.previous.x, m.position.x),
                    lerp(m.previous.y, m.position.y),
                    lerp(m.previous.z, m.position.z),
                ];
                let half = f64::from(m.width()) / 2.0;
                cuboid(
                    [x - half, y, z - half],
                    [x + half, y + f64::from(m.height()), z + half],
                    if aimed == Some(i) { RED } else { WHITE },
                );
            }
            for p in &self.creatures.projectiles {
                let size = p.kind.size();
                let half = size / 2.0;
                let [x, y, z] = [
                    lerp(p.previous.x, p.position.x),
                    lerp(p.previous.y, p.position.y),
                    lerp(p.previous.z, p.position.z),
                ];
                cuboid(
                    [x - half, y, z - half],
                    [x + half, y + size, z + half],
                    WHITE,
                );
            }
        }
        if !assist.trails {
            return;
        }
        let now = self.started.elapsed().as_secs_f64();
        for trail in &self.pvp.assist.trails.list {
            let rgb = match trail.kind {
                TrailKind::Arrow => 0xFF_FF20,
                TrailKind::Pearl => 0x30_FFFF,
                TrailKind::Potion => 0xFF_30FF,
            };
            for pair in trail.points.windows(2) {
                let fade = (1.0 - (now - pair[1].1) / TRAIL_SECONDS).clamp(0.0, 1.0);
                let a = (fade * 255.0) as u32;
                if a > 0 {
                    g.line(pair[0].0, pair[1].0, a << 24 | rgb, 3.0);
                }
            }
        }
    }

    pub(super) fn pvp_status_lines(&self) -> [Option<&'static str>; 2] {
        toggle_status(
            self.settings.toggle_sprint,
            self.toggles.is_down(1),
            self.settings.toggle_crouch,
            self.toggles.is_down(0),
            self.player.as_ref().is_some_and(|p| p.sprinting),
            self.player
                .as_ref()
                .is_some_and(|p| p.pose == Pose::Crouching),
        )
    }

    pub(super) fn pvp_carried(&self) -> [u32; 3] {
        [
            "minecraft:totem_of_undying",
            "minecraft:ender_pearl",
            "minecraft:end_crystal",
        ]
        .map(|id| {
            self.inventory
                .iter()
                .chain(std::iter::once(&self.offhand))
                .flatten()
                .filter(|s| &*s.item == id)
                .map(|s| s.count)
                .sum()
        })
    }

    fn pvp_sees(&self, eye: [f64; 3], to: [f64; 3]) -> bool {
        let from = Vec3::new(eye[0], eye[1], eye[2]);
        let ray = Vec3::new(to[0] - eye[0], to[1] - eye[1], to[2] - eye[2]);
        horizon_client::arrows::clip_block_hit(
            &self.world,
            self.res.facts(),
            self.collision,
            from,
            ray,
        )
        .is_none()
    }

    pub(super) fn draw_pvp_overlays(&self, batch: &mut HudBatch) {
        let assist = self.settings.extras.pvp.assist;
        if self.screen != Screen::Playing {
            return;
        }
        let atlas = &self.gui.atlas;
        let (w, h) = (batch.width, batch.height);
        if assist.damage_flash
            && let Some(at) = self.pvp.assist.damage_at
        {
            let left = 1.0 - at.elapsed().as_secs_f32() / FLASH_SECONDS;
            if left > 0.0 {
                let a = (left * 0.6 * 255.0) as u8;
                batch.fill(atlas, 0.0, 0.0, w, h, rgba(255, 0, 0, a));
            }
        }
        if !(assist.countdown
            && self.camera_type == horizon_client::camera::CameraType::FirstPerson)
        {
            return;
        }
        let partial = self.clock.fraction() as f32;
        let Some(eye) = self.eye_position() else {
            return;
        };
        let view = View::looking(
            view_vector(self.yaw, self.pitch),
            self.fov_degrees(partial, eye),
            w,
            h,
        );
        let t = f64::from(partial);
        for tnt in &self.tnts {
            let at = [
                tnt.previous.x + t * (tnt.position.x - tnt.previous.x),
                tnt.previous.y + t * (tnt.position.y - tnt.previous.y) + 1.4,
                tnt.previous.z + t * (tnt.position.z - tnt.previous.z),
            ];
            let rel = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
            if rel.iter().map(|v| v * v).sum::<f64>() > 64.0 * 64.0 {
                continue;
            }
            let Some((x, y)) = view.project(rel) else {
                continue;
            };
            let shown = [0.49, 0.9]
                .iter()
                .any(|up| self.pvp_sees(eye, [at[0], at[1] - 1.4 + up, at[2]]));
            if !shown {
                continue;
            }
            let fuse = (tnt.fuse as f32 - partial + 1.0).max(0.0);
            let text = format!("{:.1}", fuse / 20.0);
            let colour = if fuse <= 20.0 {
                rgba(255, 85, 85, 255)
            } else {
                rgba(255, 170, 0, 255)
            };
            let tw = HudBatch::text_width(atlas, &text);
            batch.text(
                atlas,
                &text,
                (x - tw / 2.0).round(),
                (y - 4.0).round(),
                colour,
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::game::native_entity_refs::tests::with_game;
    use horizon_client::chunk::Chunk;
    use std::sync::Arc;

    #[test]
    #[ignore = "daily"]
    fn a_wall_hides_the_tnt_countdown() {
        with_game(|game| {
            game.world
                .chunks
                .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
            let (eye, tnt) = ([0.5, 101.6, 0.5], [8.5, 100.49, 0.5]);
            assert!(game.pvp_sees(eye, tnt));
            let stone = game
                .pack
                .assets
                .registry
                .default_state("minecraft:stone")
                .unwrap();
            for y in 99..103 {
                game.world.set(4, y, 0, stone).unwrap();
            }
            assert!(!game.pvp_sees(eye, tnt));
            assert!(game.pvp_sees(eye, [3.5, 100.49, 0.5]));
        });
    }
}
