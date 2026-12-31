// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) Microcontrollers
// https://codeberg.org/MicrocontrollersDev/RenderTweaks
// Commit 1d2c76f8c60b32124b650e59dcaac627099cadec
// Sources: NoShading.java, util/foliage/HideFoliage.java, util/fire/CroppedFireModel.java,
// util/fire/FireQuadCropper.java, mixin/BlockBehaviourMixin.java (hidden foliage),
// mixin/ClientLevelMixin.java, mixin/CloudRendererMixin.java, mixin/LightingMixin.java,
// mixin/WorldBorderRendererMixin.java, mixin/FishingHookRendererMixin.java,
// mixin/FishingHookRenderStateMixin.java,
// mixin/LightningBoltRendererMixin.java

use crate::{
    border_render::BorderRenderState, models::catalog::BakedFace, worldborder::BorderStatus,
};
use glam::Vec3;
use horizon_hooks::look::World;
use std::cell::Cell;
use std::sync::atomic::{AtomicU16, Ordering};

const FIRE_PERCENT: u16 = 0x7F;
const NO_SHADING: u16 = 1 << 7;
const HIDE_PLANTS: u16 = 1 << 8;

pub const FLAT_LIGHTS: (Vec3, Vec3) = (Vec3::splat(10000.0), Vec3::splat(-10000.0));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terrain(u16);

impl Terrain {
    pub(crate) const VANILLA: Self = Self(100);

    pub fn new(no_shading: bool, fire_percent: u8, hide_plants: bool) -> Self {
        Self(
            u16::from(fire_percent.min(100))
                | if no_shading { NO_SHADING } else { 0 }
                | if hide_plants { HIDE_PLANTS } else { 0 },
        )
    }

    pub(crate) fn hide_plants(self) -> bool {
        self.0 & HIDE_PLANTS != 0
    }

    pub(crate) fn fire_crop(self) -> Option<f32> {
        let percent = self.0 & FIRE_PERCENT;
        (percent < 100).then(|| f32::from(percent) / 100.0)
    }
}

impl Default for Terrain {
    fn default() -> Self {
        Self::VANILLA
    }
}

#[derive(Debug)]
pub(crate) struct SharedTerrain(AtomicU16);

impl SharedTerrain {
    pub(crate) const fn new(terrain: Terrain) -> Self {
        Self(AtomicU16::new(terrain.0))
    }

    pub(crate) fn store(&self, terrain: Terrain) {
        self.0.store(terrain.0, Ordering::Relaxed);
    }

    pub(crate) fn load(&self) -> Terrain {
        Terrain(self.0.load(Ordering::Relaxed))
    }
}

static DRAWN: SharedTerrain = SharedTerrain::new(Terrain::VANILLA);

thread_local! {
    static MESHED: Cell<Option<Terrain>> = const { Cell::new(None) };
}

pub fn set_drawn(terrain: Terrain) {
    DRAWN.store(terrain);
}

pub(crate) fn meshed<T>(terrain: Terrain, mesh: impl FnOnce() -> T) -> T {
    let before = MESHED.replace(Some(terrain));
    let mesh = mesh();
    MESHED.set(before);
    mesh
}

#[inline]
pub fn no_shading() -> bool {
    MESHED.get().unwrap_or_else(|| DRAWN.load()).0 & NO_SHADING != 0
}

pub(crate) fn is_foliage(name: &str) -> bool {
    matches!(
        name,
        "minecraft:short_grass"
            | "minecraft:tall_grass"
            | "minecraft:short_dry_grass"
            | "minecraft:tall_dry_grass"
            | "minecraft:fern"
            | "minecraft:large_fern"
            | "minecraft:bush"
            | "minecraft:dead_bush"
            | "minecraft:firefly_bush"
            | "minecraft:seagrass"
            | "minecraft:tall_seagrass"
    )
}



pub(crate) enum Cropped {
    Whole,
    Gone,
    Part(BakedFace),
}

pub(crate) fn crop(face: &BakedFace, max_y: f32) -> Cropped {
    if max_y <= 0.0 {
        return Cropped::Gone;
    }
    let (positions, uv) = (&face.quad.positions, &face.quad.uv);
    if positions.iter().all(|p| p[1] <= max_y) {
        return Cropped::Whole;
    }
    if positions.iter().all(|p| p[1] >= max_y) {
        return Cropped::Gone;
    }
    let mut quad = face.quad.clone();
    for (i, p) in positions.iter().enumerate() {
        if p[1] <= max_y {
            continue;
        }
        let (prev, next, opp) = ((i + 3) & 3, (i + 1) & 3, (i + 2) & 3);
        let j = if positions[prev][1] <= max_y {
            prev
        } else if positions[next][1] <= max_y {
            next
        } else {
            opp
        };
        let pj = positions[j];
        let t = (max_y - p[1]) / (pj[1] - p[1]);
        quad.positions[i] = [p[0] + (pj[0] - p[0]) * t, max_y, p[2] + (pj[2] - p[2]) * t];
        quad.uv[i] = [0, 1].map(|k| uv[i][k] + (uv[j][k] - uv[i][k]) * t);
    }
    Cropped::Part(BakedFace::new(
        quad,
        face.layer,
        face.opaque,
        face.translucent,
        face.fusion,
    ))
}



pub fn change_world_border(look: &World, status: BorderStatus, state: &mut BorderRenderState) {
    if state.alpha <= 0.0 {
        return;
    }
    let border = match status {
        BorderStatus::Stationary => look.border_still,
        BorderStatus::Growing => look.border_growing,
        BorderStatus::Shrinking => look.border_shrinking,
    };
    if let Some(argb) = border.colour {
        state.tint = argb & 0x00FF_FFFF;
    }
    if border.opacity != 1.0 {
        state.alpha *= f64::from(border.opacity);
    }
}

pub fn hooked_on_camera(
    look: &World,
    hooked_in: Option<u32>,
    camera: u32,
    first_person: bool,
) -> bool {
    look.hide_hooked_bobber && first_person && hooked_in == Some(camera)
}

pub fn vertex_colour(argb: Option<u32>, vanilla: u32) -> u32 {
    let Some(argb) = argb else {
        return vanilla;
    };
    let [_, r, g, b] = argb.to_be_bytes();
    u32::from_le_bytes([r, g, b, (vanilla >> 24) as u8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pvp::Pvp;

    fn pvp(lines: &[(&str, &str)]) -> World {
        let mut p = Pvp::default();
        for (key, value) in lines {
            assert!(p.parse_line(key, value), "{key}");
        }
        p.look().world
    }

    #[test]
    fn a_mesh_job_keeps_the_look_of_the_player_who_queued_it() {
        let (flat, plain) = (Terrain::new(true, 0, true), Terrain::default());
        assert_eq!((flat.fire_crop(), flat.hide_plants()), (Some(0.0), true));
        assert_eq!((plain.fire_crop(), plain.hide_plants()), (None, false));
        assert!(meshed(flat, || no_shading() && !meshed(plain, no_shading) && no_shading()));
        assert!(!no_shading());
    }

    #[test]
    fn the_border_keeps_vanillas_look_until_a_state_is_changed() {
        let wall = BorderRenderState {
            tint: 0x20A0FF,
            alpha: 0.5,
            ..Default::default()
        };
        let mut state = wall;
        change_world_border(&World::default(), BorderStatus::Stationary, &mut state);
        assert_eq!(state, wall);
        let look = pvp(&[
            ("borderStillColour", "red"),
            ("borderStillOpacity", "50"),
            ("borderGrowingOpacity", "0"),
        ]);
        change_world_border(&look, BorderStatus::Stationary, &mut state);
        assert_eq!((state.tint, state.alpha), (0xFF0000, 0.25));
        let mut state = wall;
        change_world_border(&look, BorderStatus::Growing, &mut state);
        assert_eq!(state.alpha, 0.0);
        let mut state = wall;
        change_world_border(&look, BorderStatus::Shrinking, &mut state);
        assert_eq!(state, wall);
    }

    #[test]
    fn a_flame_is_cut_level_and_its_picture_does_not_stretch() {
        use horizon_assets::{bake::ModelQuad, model::Direction};
        let face = |top: f32| {
            BakedFace::new(
                ModelQuad {
                    positions: [[0.0, top, 0.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, top, 0.0]],
                    uv: [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]],
                    facing: Direction::South,
                    cull: None,
                    material: horizon_assets::model::Material {
                        sprite: String::new(),
                        force_translucent: false,
                    },
                    tint_index: -1,
                    shade_direction_override: None,
                    light_emission: 0,
                    light: [0; 2],
                    color: None,
                    ambient_occlusion: None,
                    render_type: None,
                    shade: true,
                },
                0,
                false,
                false,
                None,
            )
        };
        assert!(matches!(crop(&face(0.5), 0.5), Cropped::Whole));
        assert!(matches!(crop(&face(0.5), 0.0), Cropped::Gone));
        let Cropped::Part(cut) = crop(&face(1.0), 0.5) else {
            panic!("the flame is higher than the limit");
        };
        assert_eq!(cut.quad.positions.map(|p| p[1]), [0.5, 0.0, 0.0, 0.5]);
        assert_eq!(cut.quad.uv, [[0.0, 0.5], [0.0, 1.0], [1.0, 1.0], [1.0, 0.5]]);
    }

    #[test]
    fn only_a_bobber_on_the_camera_hides_and_only_in_first_person() {
        let look = pvp(&[("hideHookedBobber", "true")]);
        assert!(hooked_on_camera(&look, Some(7), 7, true));
        assert!(!hooked_on_camera(&look, Some(7), 7, false));
        assert!(!hooked_on_camera(&look, Some(8), 7, true));
        assert!(!hooked_on_camera(&look, None, 7, true));
        assert!(!hooked_on_camera(&World::default(), Some(7), 7, true));
    }

    #[test]
    fn a_vertex_colour_keeps_vanillas_opacity() {
        assert_eq!(vertex_colour(None, 0x4C7F_7272), 0x4C7F_7272);
        assert_eq!(vertex_colour(Some(0xFFFF_0000), 0x4C7F_7272), 0x4C00_00FF);
    }
}
