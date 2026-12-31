// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/MesheliumScaling.java
//   common/src/main/java/com/deds/meshelium/vk/TerrainDrawer.java
//   common/src/main/java/com/deds/meshelium/vk/TerrainOcclusion.java
//   common/src/main/java/com/deds/meshelium/vk/OcclusionHalfResTarget.java
//   common/src/main/java/com/deds/meshelium/vk/TerrainDrawPipeline.java

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec4};



pub const STANDARD_MAX_REGIONS: u32 = 2048;
pub const STANDARD_DISPATCH_CAPACITY: u32 = 512;
pub const STANDARD_ARENA_BYTES: u64 = 256 << 20;
pub const ARENA_BLOCK_PREFERRED_BYTES: u64 = 512 << 20;
pub const ARENA_MAX_BLOCKS: u32 = 16;
pub const STANDARD_RENDER_DISTANCE: u32 = 32;
pub const MESH_STAGE_OTHER_STORAGE: u32 = 2;



pub const MODE_MASK: u32 = 0;
pub const MODE_PHASE_A: u32 = 1;
pub const MODE_PHASE_B: u32 = 2;
pub const NO_MASK: u32 = u32::MAX;
pub const NO_GATE: u32 = u32::MAX;
pub const CULL_OFF_DIST2: f32 = 3.4e38;
pub const OCC_NEAR_SLACK: f32 = 0.05;
pub const INFLATE_PIXELS: f32 = 2.8284;



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scaling {
    pub max_regions: u32,
    pub dispatch_capacity: u32,
    pub arena_block_bytes: u64,
    pub arena_max_blocks: u32,
}



impl Scaling {
    pub fn compute(render_distance: u32, limits: &wgpu::Limits, arena_ceiling_bytes: u64) -> Self {
        let cap = ARENA_BLOCK_PREFERRED_BYTES
            .min(limits.max_storage_buffer_binding_size)
            .min(limits.max_buffer_size);
        let arena_block_bytes = 1 << cap.ilog2();
        let arena_max_blocks = arena_ceiling_bytes
            .div_ceil(arena_block_bytes)
            .min(u64::from(ARENA_MAX_BLOCKS)) as u32;
        let arena_max_blocks = arena_max_blocks
            .min(
                limits
                    .max_storage_buffers_per_shader_stage
                    .saturating_sub(MESH_STAGE_OTHER_STORAGE),
            )
            .max(1);
        let (max_regions, dispatch_capacity) = if render_distance <= STANDARD_RENDER_DISTANCE {
            (STANDARD_MAX_REGIONS, STANDARD_DISPATCH_CAPACITY)
        } else {
            let pinned = (render_distance / 8 + 1) * 8;
            let regions = (2 * regions_touched(pinned)).next_multiple_of(256);
            let regions = regions.max(STANDARD_MAX_REGIONS);
            (regions, regions)
        };
        Self {
            max_regions,
            dispatch_capacity,
            arena_block_bytes,
            arena_max_blocks,
        }
    }
}



pub fn regions_touched(render_distance: u32) -> u32 {
    let chunks = 2 * render_distance + 1;
    let horizontal = chunks.div_ceil(8) + 1;
    horizontal * horizontal * 7
}



#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MesheliumScene {
    pub model_view_proj_mat: [[f32; 4]; 4],
    pub scene_misc: [f32; 4],
    pub frustum_planes: [[f32; 4]; 6],
    pub camera_chunk: [i32; 4],
    pub cull_misc: [f32; 4],
}



impl MesheliumScene {
    pub fn new(
        model_view_proj_mat: Mat4,
        camera_chunk: [i32; 3],
        plant_cull_chunks: u32,
        sub_pixel_cull_chunks: u32,
        target_size: [u32; 2],
    ) -> Self {
        let [x, y, z] = camera_chunk;
        let dist2 = |chunks: u32| match chunks {
            0 => CULL_OFF_DIST2,
            _ => (chunks as f32 * 16.0).powi(2),
        };
        Self {
            model_view_proj_mat: model_view_proj_mat.to_cols_array_2d(),
            scene_misc: [0.0; 4],
            frustum_planes: frustum_planes(&model_view_proj_mat).map(Into::into),
            camera_chunk: [x, y, z, 0],
            cull_misc: [
                dist2(plant_cull_chunks),
                dist2(sub_pixel_cull_chunks),
                target_size[0] as f32,
                target_size[1] as f32,
            ],
        }
    }
}



pub fn frustum_planes(m: &Mat4) -> [Vec4; 6] {
    let [x, y, z, w] = [0, 1, 2, 3].map(|row| m.row(row));
    [w + x, w - x, w + y, w - y, w + z, w - z]
}



#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct TerrainPush {
    pub origin_rel_camera: [f32; 3],
    pub region_index: u32,
    pub mask_slot: u32,
    pub vis_mode: u32,
    pub frame_stamp: u32,
    pub stats_flags: u32,
}



#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct DirectPush {
    pub origin_rel_camera: [f32; 3],
    pub first_quad: u32,
    pub quad_count: u32,
    pub gate_index: u32,
    pub frame_stamp: u32,
    pub pad: u32,
}



#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct OccPush {
    pub frame_stamp: u32,
    pub inflate_k: f32,
    pub near_r: f32,
    pub diag_base: u32,
}



#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct OccRegion {
    pub origin: [f32; 4],
    pub region_id: u32,
    pub section_count: u32,
    pub occ_min: u32,
    pub occ_max: u32,
}



pub fn gate_index(pos_key: u32, global_section_index: u32) -> u32 {
    if global_section_index > 0xF_FFFF {
        return NO_GATE;
    }
    pos_key << 20 | global_section_index
}



pub fn half_res_slack(m00: f32, m11: f32, half_size: [u32; 2], near: f32) -> Option<[f32; 2]> {
    let (a00, a11) = (m00.abs(), m11.abs());
    let scale = (half_size[0] as f32 * a00).min(half_size[1] as f32 * a11);
    if !(scale > 0.0) {
        return None;
    }
    let (w, h) = (f64::from(a00), f64::from(a11));
    let corner = (1.0 + 1.0 / (w * w) + 1.0 / (h * h)).sqrt();
    let near_r = (f64::from(near) * corner) as f32 + OCC_NEAR_SLACK;
    Some([INFLATE_PIXELS / scale, near_r])
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn layouts_match_the_shader_blocks() {
        assert_eq!(size_of::<MesheliumScene>(), 208);
        assert_eq!(size_of::<TerrainPush>(), 32);
        assert_eq!(size_of::<DirectPush>(), 32);
        assert_eq!(size_of::<OccPush>(), 16);
        assert_eq!(size_of::<OccRegion>(), 32);
        assert_eq!(std::mem::offset_of!(MesheliumScene, frustum_planes), 80);
        assert_eq!(std::mem::offset_of!(MesheliumScene, camera_chunk), 176);
        assert_eq!(std::mem::offset_of!(MesheliumScene, cull_misc), 192);
    }



    #[test]
    fn frustum_planes_keep_what_the_matrix_shows() {
        let m = Mat4::perspective_infinite_reverse_rh(1.0, 1.5, 0.05);
        let planes = frustum_planes(&m);
        let inside = |p: [f32; 3]| {
            planes
                .iter()
                .all(|plane| plane.dot(Vec4::new(p[0], p[1], p[2], 1.0)) >= 0.0)
        };
        assert!(inside([0.0, 0.0, -10.0]));
        assert!(!inside([0.0, 0.0, 10.0]));
        assert!(!inside([20.0, 0.0, -10.0]));
        assert!(!inside([0.0, -20.0, -10.0]));
        assert!(!inside([0.0, 0.0, -0.01]));
    }



    #[test]
    fn scaling_follows_the_mod() {
        let limits = wgpu::Limits {
            max_storage_buffer_binding_size: u64::from(u32::MAX),
            max_buffer_size: 1 << 40,
            max_storage_buffers_per_shader_stage: 64,
            ..Default::default()
        };
        let standard = Scaling::compute(32, &limits, 4 << 30);
        assert_eq!(
            (standard.max_regions, standard.dispatch_capacity),
            (2048, 512)
        );
        assert_eq!(standard.arena_block_bytes, 512 << 20);
        assert_eq!(standard.arena_max_blocks, 8);
        assert_eq!(regions_touched(72), 2800);
        let far = Scaling::compute(64, &limits, 1);
        assert_eq!((far.max_regions, far.dispatch_capacity), (5632, 5632));
        assert_eq!(far.arena_max_blocks, 1);
        assert_eq!(gate_index(153, 0x1_2345), 0x0991_2345);
        assert_eq!(gate_index(153, 1 << 20), NO_GATE);
    }
}
