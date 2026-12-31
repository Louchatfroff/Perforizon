// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/vk/TerrainDrawer.java
//   common/src/main/java/com/deds/meshelium/vk/TerrainDrawPipeline.java
//   common/src/main/java/com/deds/meshelium/vk/MesheliumFrameLists.java

use super::layouts::{
    DirectPush, MODE_MASK, MODE_PHASE_A, MODE_PHASE_B, MesheliumScene, NO_GATE, NO_MASK, OccRegion,
    TerrainPush, frustum_planes, gate_index,
};
use super::occlusion_half_res_target::{HalfResView, OcclusionHalfResTarget};
use super::pipelines::TerrainPipelines;
use super::quad_facing::{QuadFacing, TRANSLUCENT_SLOT};
use super::region_store::{RegionSnapshot, pos_key};
use super::shaders::{ARENA_BINDING, TASK_WG_SECTIONS};
use super::terrain_occlusion::{READBACK_LAG, Stats, TerrainOcclusion, bind_group, storage};
use super::terrain_residency::{SectionDraw, TerrainResidency, TranslucentDraw};
use crate::gfx::frame_targets;
use crate::gfx::upload::Uploads;
use glam::{DVec3, Mat4, Vec3, Vec4};



const SECTION_SIZE: Vec3 = Vec3::splat(16.0);
const REGION_SIZE: Vec3 = Vec3::new(128.0, 64.0, 128.0);
const MASK_BYTES: u64 = 32;
const FIRST_FRAME_STAMP: u32 = 16;



#[derive(Clone, Copy)]
pub struct CameraState {
    pub pos: DVec3,
    pub eye: Vec3,
    pub cull_matrix: Mat4,
    pub view_proj: Mat4,
    pub unjittered_view_proj: Mat4,
    pub jitter_phases: u32,
    pub extent: [u32; 2],
    pub half_res: Option<HalfResView>,
}



#[derive(Clone, Copy, PartialEq, Eq)]
struct CullKey {
    epoch: u64,
    pos: [u64; 3],
    frustum: [u32; 16],
    capacity: u32,
    region_count: usize,
}



#[derive(Clone, Copy, PartialEq, Eq)]
struct SkipKey {
    epoch: u64,
    pos: [u64; 3],
    frustum: [u32; 16],
    view_proj: [u32; 16],
    jitter_phases: u32,
    extent: [u32; 2],
    half_res: bool,
}



struct Region {
    origin: Vec3,
    id: u32,
    slot: Option<u32>,
    groups: u32,
}



pub struct TerrainDrawer {
    device: wgpu::Device,
    pub residency: TerrainResidency,
    plain: TerrainPipelines,
    hdr: Option<TerrainPipelines>,
    occlusion: TerrainOcclusion,
    scene: wgpu::Buffer,
    occ_list: wgpu::Buffer,
    masks: wgpu::Buffer,
    capacity: u32,
    terrain_groups: [wgpu::BindGroup; 2],
    buffers_epoch: u64,
    frame_serial: u64,
    occ_frame_stamp: u32,
    occlusion_culled: bool,
    cull_key: Option<CullKey>,
    dispatched: Vec<Region>,
    occ_entries: Vec<OccRegion>,
    occ_rastered_regions: Vec<bool>,
    region_masks: Vec<[u32; 8]>,
    mask_entries: Vec<[u32; 8]>,
    cpu_culled: bool,
    visible: Vec<u32>,
    runs: Vec<DirectPush>,
    dispatch_signature: u64,
    prev_occlusion_signature: u64,
    skip_key: Option<SkipKey>,
    skip_last_serial: u64,
    phase_b_skipped: bool,
    stats_frames: i64,
    last_read_stats_frame: i64,
    last_phase_b_stats_frame: i64,
    last_dispatch_change_stats_frame: i64,
    skip_input_change_stats_frame: i64,
    drawn_sections: u32,
    translucent: Vec<DirectPush>,
    trans_keys: Vec<(u64, u32)>,
}



impl TerrainDrawer {
    pub fn new(
        device: &wgpu::Device,
        group0: &wgpu::BindGroupLayout,
        color_format: wgpu::TextureFormat,
        plain_constants: &[(&str, f64)],
        hdr_constants: Option<&[(&str, f64)]>,
        residency: TerrainResidency,
    ) -> Option<Self> {
        let pipelines = |constants: &[(&str, f64)]| {
            TerrainPipelines::new(
                device,
                group0,
                color_format,
                residency.arena_max_blocks(),
                residency.arena_block_shift(),
                constants,
            )
        };
        let plain = pipelines(plain_constants);
        let hdr = hdr_constants.map(pipelines);
        let scene = frame_targets::buffer(
            device,
            "Meshelium scene",
            size_of::<MesheliumScene>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        )?;
        let capacity = residency.dispatch_capacity();
        let (occ_list, masks) = frame_lists(device, capacity)?;
        let occlusion = TerrainOcclusion::create(
            device,
            residency.max_regions(),
            &occ_list,
            &scene,
            residency.section_records(),
        )?;
        let terrain_groups = terrain_groups(device, &plain, &residency, &occlusion, &scene, &masks);
        Some(Self {
            device: device.clone(),
            plain,
            hdr,
            occlusion,
            scene,
            occ_list,
            masks,
            capacity,
            terrain_groups,
            buffers_epoch: residency.buffers_epoch(),
            residency,
            frame_serial: 0,
            occ_frame_stamp: FIRST_FRAME_STAMP,
            occlusion_culled: false,
            cull_key: None,
            dispatched: Vec::new(),
            occ_entries: Vec::new(),
            occ_rastered_regions: Vec::new(),
            region_masks: Vec::new(),
            mask_entries: Vec::new(),
            cpu_culled: false,
            visible: Vec::new(),
            runs: Vec::new(),
            dispatch_signature: 0,
            prev_occlusion_signature: 0,
            skip_key: None,
            skip_last_serial: 0,
            phase_b_skipped: false,
            stats_frames: 0,
            last_read_stats_frame: -1,
            last_phase_b_stats_frame: -1,
            last_dispatch_change_stats_frame: 0,
            skip_input_change_stats_frame: 0,
            drawn_sections: 0,
            translucent: Vec::new(),
            trans_keys: Vec::new(),
        })
    }



    pub fn take_residency(&mut self, from: &mut Self) {
        std::mem::swap(&mut self.residency, &mut from.residency);
        for drawer in [self, from] {
            drawer.buffers_epoch = u64::MAX;
            drawer.cull_key = None;
            drawer.skip_key = None;
        }
    }



    pub fn begin_frame(
        &mut self,
        uploads: &mut Uploads,
        copies: &mut Option<wgpu::CommandEncoder>,
        render_distance: u32,
    ) -> bool {
        self.frame_serial += 1;
        self.occlusion_culled = false;
        self.cpu_culled = false;
        self.residency.ensure_render_distance(render_distance);
        self.residency.pump(uploads, copies) && self.ensure_frame_lists()
    }



    fn ensure_frame_lists(&mut self) -> bool {
        let capacity = self.residency.dispatch_capacity();
        let max_regions = self.residency.max_regions();
        if capacity == self.capacity
            && max_regions == self.occlusion.max_regions()
            && self.buffers_epoch == self.residency.buffers_epoch()
        {
            return true;
        }
        if capacity != self.capacity {
            let Some((occ_list, masks)) = frame_lists(&self.device, capacity) else {
                return false;
            };
            self.occ_list = occ_list;
            self.masks = masks;
            self.capacity = capacity;
            self.cull_key = None;
            self.buffers_epoch = u64::MAX;
        }
        if !self.occlusion.rebuild(
            max_regions,
            &self.occ_list,
            &self.scene,
            self.residency.section_records(),
        ) {
            return false;
        }
        self.terrain_groups = terrain_groups(
            &self.device,
            &self.plain,
            &self.residency,
            &self.occlusion,
            &self.scene,
            &self.masks,
        );
        self.buffers_epoch = self.residency.buffers_epoch();
        self.last_dispatch_change_stats_frame = self.stats_frames;
        true
    }



    pub fn draw_occlusion_culled(
        &mut self,
        uploads: &mut Uploads,
        encoder: &mut wgpu::CommandEncoder,
        camera: &CameraState,
    ) {
        self.occ_frame_stamp = self.occ_frame_stamp.wrapping_add(1);
        let key = CullKey {
            epoch: self.residency.draw_epoch(),
            pos: camera.pos.to_array().map(f64::to_bits),
            frustum: camera.cull_matrix.to_cols_array().map(f32::to_bits),
            capacity: self.capacity,
            region_count: self.residency.regions().len(),
        };
        let cached_cull_fresh = self.cached_cull_fresh(&key);
        if !cached_cull_fresh {
            self.cull_regions(camera);
            self.cc_store_key(key);
        }
        if self.dispatch_signature != self.prev_occlusion_signature {
            self.prev_occlusion_signature = self.dispatch_signature;
            self.last_dispatch_change_stats_frame = self.stats_frames;
        }
        if self.dispatched.is_empty() {
            self.drawn_sections = 0;
            return;
        }
        if !cached_cull_fresh {
            sort_regions_front_to_back(&mut self.dispatched);
        }
        self.pull_gpu_stats();
        let half_res = self
            .occlusion
            .arm_half_res(camera.half_res.as_ref(), camera.extent);
        self.phase_b_skipped = self.phase_b_cpu_skip_decide(camera, half_res);
        self.upload_scene(uploads, encoder, camera);
        uploads.buffer(
            encoder,
            &self.occ_list,
            0,
            bytemuck::cast_slice(&self.occ_entries),
        );
        self.occlusion_culled = true;
    }



    fn cached_cull_fresh(&self, key: &CullKey) -> bool {
        self.cull_key.as_ref() == Some(key)
    }



    fn cc_store_key(&mut self, key: CullKey) {
        self.cull_key = Some(key);
    }



    fn cull_regions(&mut self, camera: &CameraState) {
        let planes = frustum_planes(&camera.cull_matrix);
        self.dispatched.clear();
        self.occ_entries.clear();
        self.occ_rastered_regions.clear();
        self.occ_rastered_regions
            .resize(self.residency.max_regions() as usize, false);
        let mut signature = 0;
        for region in self.residency.regions() {
            let Some(origin) = visible_origin(region, camera.pos, &planes) else {
                continue;
            };
            let slot = self.dispatched.len() as u32;
            let slot = (slot < self.capacity).then_some(slot);
            if slot.is_some() {
                self.occ_rastered_regions[region.id as usize] = true;
                self.occ_entries.push(OccRegion {
                    origin: origin.extend(0.0).to_array(),
                    region_id: region.id,
                    section_count: region.count,
                    occ_min: region.occ_min,
                    occ_max: region.occ_max,
                });
            }
            self.dispatched.push(Region {
                origin,
                id: region.id,
                slot,
                groups: region.count.div_ceil(TASK_WG_SECTIONS),
            });
            signature += region_signature(region.id);
        }
        self.dispatch_signature = signature;
    }



    pub fn begin_visible_sections(&mut self, cpu_culling: bool) {
        self.cpu_culled = cpu_culling;
        self.visible.clear();
        self.region_masks.clear();
        if cpu_culling {
            return;
        }
        self.region_masks
            .resize(self.residency.max_regions() as usize, [0; 8]);
    }



    pub fn mark_visible_section(&mut self, id: u32) {
        if self.cpu_culled {
            self.visible.push(id);
        } else if let Some((section, index)) = self.residency.resident_section(id) {
            let pos_key = pos_key(section);
            self.region_masks[(index >> 8) as usize][pos_key >> 5] |= 1 << (pos_key & 31);
        }
    }



    pub fn draw_visible_sections(
        &mut self,
        uploads: &mut Uploads,
        encoder: &mut wgpu::CommandEncoder,
        camera: &CameraState,
    ) {
        if self.cpu_culled {
            self.draw_cpu_culled(uploads, encoder, camera);
        } else {
            self.draw_task_culled(uploads, encoder, camera);
        }
    }



    fn draw_cpu_culled(
        &mut self,
        uploads: &mut Uploads,
        encoder: &mut wgpu::CommandEncoder,
        camera: &CameraState,
    ) {
        self.cull_key = None;
        self.dispatched.clear();
        self.runs.clear();
        let planes = frustum_planes(&camera.cull_matrix);
        let camera_chunk = camera_chunk(camera);
        let mut visible_sections = 0;
        for &id in &self.visible {
            let Some(draw) = self.residency.section_draw(id) else {
                continue;
            };
            let origin = (section_origin(draw.section) - camera.pos).as_vec3();
            if !in_frustum(&planes, origin, SECTION_SIZE) {
                continue;
            }
            let runs = self.runs.len();
            facing_runs(&draw, camera_chunk, |first_quad, quad_count| {
                push_run(&mut self.runs, origin, first_quad, quad_count);
            });
            visible_sections += u32::from(self.runs.len() > runs);
        }
        self.drawn_sections = visible_sections;
        if !self.runs.is_empty() {
            self.upload_scene(uploads, encoder, camera);
        }
    }



    fn draw_task_culled(
        &mut self,
        uploads: &mut Uploads,
        encoder: &mut wgpu::CommandEncoder,
        camera: &CameraState,
    ) {
        self.cull_key = None;
        let planes = frustum_planes(&camera.cull_matrix);
        self.dispatched.clear();
        self.mask_entries.clear();
        let mut visible_in = 0;
        for region in self.residency.regions() {
            let Some(origin) = visible_origin(region, camera.pos, &planes) else {
                continue;
            };
            let slot = self.dispatched.len() as u32;
            let slot = (slot < self.capacity).then_some(slot);
            if slot.is_some() {
                let mask = self.region_masks[region.id as usize];
                let population: u32 = mask.iter().map(|word| word.count_ones()).sum();
                if population == 0 {
                    continue;
                }
                self.mask_entries.push(mask);
                visible_in += population;
            } else {
                visible_in += region.count;
            }
            self.dispatched.push(Region {
                origin,
                id: region.id,
                slot,
                groups: region.count.div_ceil(TASK_WG_SECTIONS),
            });
        }
        self.drawn_sections = visible_in;
        if self.dispatched.is_empty() {
            return;
        }
        sort_regions_front_to_back(&mut self.dispatched);
        self.upload_scene(uploads, encoder, camera);
        uploads.buffer(
            encoder,
            &self.masks,
            0,
            bytemuck::cast_slice(&self.mask_entries),
        );
    }



    fn upload_scene(
        &self,
        uploads: &mut Uploads,
        encoder: &mut wgpu::CommandEncoder,
        camera: &CameraState,
    ) {
        let scene =
            MesheliumScene::new(camera.view_proj, camera_chunk(camera), 0, 0, camera.extent);
        uploads.buffer(encoder, &self.scene, 0, bytemuck::bytes_of(&scene));
    }



    pub fn occluding(&self) -> bool {
        self.occlusion_culled
    }



    pub fn phase_b(&self) -> bool {
        self.occlusion_culled && !self.phase_b_skipped
    }



    pub fn drawn_sections(&self) -> u32 {
        self.drawn_sections
    }



    pub fn half_res_target(&mut self) -> Option<&mut OcclusionHalfResTarget> {
        self.occlusion.half_res_target()
    }



    pub fn disarm_half_res(&mut self) {
        self.occlusion.disarm_half_res();
    }



    pub fn draw_calls(&self) -> usize {
        if self.cpu_culled {
            return self.runs.len();
        }
        let phases = 1 + usize::from(self.phase_b());
        self.dispatched.len() * phases + 2 * usize::from(self.occlusion_culled)
    }



    pub fn record_phase_a(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        group0: &wgpu::BindGroup,
        hdr: bool,
    ) {
        if self.cpu_culled {
            self.record_runs(pass, group0, hdr);
        } else if self.occlusion_culled {
            self.record_phase_draws(pass, group0, hdr, MODE_PHASE_A);
        } else {
            self.record_phase_draws(pass, group0, hdr, MODE_MASK);
        }
    }



    pub fn record_phase_b(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        group0: &wgpu::BindGroup,
        hdr: bool,
    ) {
        self.record_phase_draws(pass, group0, hdr, MODE_PHASE_B);
    }



    fn record_runs(&self, pass: &mut wgpu::RenderPass<'_>, group0: &wgpu::BindGroup, hdr: bool) {
        if self.runs.is_empty() {
            return;
        }
        let pipelines = self.pipelines(hdr);
        pass.set_pipeline(pipelines.direct());
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, self.terrain_group(), &[]);
        for push in &self.runs {
            pass.set_immediates(0, bytemuck::bytes_of(push));
            pass.draw_mesh_tasks(push.quad_count.div_ceil(pipelines.quads.mesh), 1, 1);
        }
    }



    fn record_phase_draws(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        group0: &wgpu::BindGroup,
        hdr: bool,
        mode: u32,
    ) {
        if self.dispatched.is_empty() {
            return;
        }
        pass.set_pipeline(&self.pipelines(hdr).task_cull);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, self.terrain_group(), &[]);
        for region in &self.dispatched {
            let (vis_mode, mask_slot) = match (region.slot, mode) {
                (Some(slot), MODE_MASK) => (MODE_MASK, slot),
                (Some(_), _) => (mode, NO_MASK),
                (None, MODE_PHASE_B) => continue,
                (None, _) => (MODE_MASK, NO_MASK),
            };
            let push = TerrainPush {
                origin_rel_camera: region.origin.to_array(),
                region_index: region.id,
                mask_slot,
                vis_mode,
                frame_stamp: self.occ_frame_stamp,
                stats_flags: u32::from(self.occlusion_culled),
            };
            pass.set_immediates(0, bytemuck::bytes_of(&push));
            pass.draw_mesh_tasks(region.groups, 1, 1);
        }
    }



    pub fn record_region_raster(&self, pass: &mut wgpu::RenderPass<'_>) {
        let count = self.occ_entries.len() as u32;
        self.occlusion
            .record_region_raster(pass, count, self.occ_frame_stamp);
    }



    pub fn record_section_raster(&self, pass: &mut wgpu::RenderPass<'_>) {
        let count = self.occ_entries.len() as u32;
        self.occlusion
            .record_section_raster(pass, count, self.occ_frame_stamp);
    }



    pub fn record_stats_transfer(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.occlusion_culled {
            self.occlusion
                .record_stats_transfer(encoder, self.stats_frames);
            self.stats_frames += 1;
        }
    }



    pub fn forget_uploads(&mut self) {
        self.residency.forget_resorts();
        self.occlusion.forget_readbacks();
        self.cull_key = None;
        self.skip_key = None;
    }



    fn pull_gpu_stats(&mut self) {
        while self.last_read_stats_frame < self.stats_frames - READBACK_LAG {
            let read_frame = self.last_read_stats_frame + 1;
            match self.occlusion.read_stats(read_frame) {
                Stats::Pending => return,
                Stats::Missing => self.last_phase_b_stats_frame = read_frame,
                Stats::Ready([masked, phase_a, phase_b, _]) => {
                    self.drawn_sections = masked + phase_a + phase_b;
                    if phase_b > 0 {
                        self.last_phase_b_stats_frame = read_frame;
                    }
                }
            }
            self.last_read_stats_frame = read_frame;
        }
    }



    fn phase_b_cpu_skip_decide(&mut self, camera: &CameraState, half_res: bool) -> bool {
        let key = SkipKey {
            epoch: self.residency.draw_epoch(),
            pos: camera.pos.to_array().map(f64::to_bits),
            frustum: camera.cull_matrix.to_cols_array().map(f32::to_bits),
            view_proj: camera
                .unjittered_view_proj
                .to_cols_array()
                .map(f32::to_bits),
            jitter_phases: camera.jitter_phases,
            extent: camera.extent,
            half_res,
        };
        let changed = self.skip_key != Some(key) || self.frame_serial != self.skip_last_serial + 1;
        self.skip_last_serial = self.frame_serial;
        self.skip_key = Some(key);
        if changed {
            self.skip_input_change_stats_frame = self.stats_frames;
        }
        let change = self
            .skip_input_change_stats_frame
            .max(self.last_dispatch_change_stats_frame);
        if camera.jitter_phases > 1 {
            let settled = change.max(self.last_phase_b_stats_frame);
            return self.last_read_stats_frame > settled + i64::from(camera.jitter_phases);
        }
        self.last_read_stats_frame >= change + 2 && self.last_phase_b_stats_frame <= change
    }



    pub fn begin_translucent(&mut self, camera: &CameraState) -> bool {
        self.translucent.clear();
        self.trans_keys.clear();
        let gated_feed = self.occlusion_culled;
        if !gated_feed {
            return false;
        }
        let planes = frustum_planes(&camera.cull_matrix);
        for (s, draw) in (0..).zip(self.residency.translucent_draws()) {
            let origin = section_origin(draw.section) - camera.pos;
            if in_frustum(&planes, origin.as_vec3(), SECTION_SIZE) {
                let d2 = (origin + 8.0).length_squared();
                self.trans_keys.push((d2.to_bits(), s));
            }
        }
        self.trans_keys.sort_unstable();
        true
    }



    pub fn push_gated_translucent(&mut self, nearest: u64, camera: DVec3) -> u32 {
        let mut pushed = 0;
        while let Some((_, s)) = self.trans_keys.pop_if(|(d2, _)| *d2 >= nearest) {
            self.push_draw(self.residency.translucent_draws()[s as usize], camera);
            pushed += 1;
        }
        pushed
    }



    pub fn push_translucent(&mut self, id: u32, camera: DVec3) -> bool {
        let Some(draw) = self.residency.translucent_draw(id) else {
            return false;
        };
        self.push_draw(draw, camera);
        true
    }



    fn push_draw(&mut self, draw: TranslucentDraw, camera: DVec3) {
        let gate = draw
            .global_section_index
            .filter(|index| {
                self.occlusion_culled && self.occ_rastered_regions[(index >> 8) as usize]
            })
            .map_or(NO_GATE, |index| {
                gate_index(pos_key(draw.section) as u32, index)
            });
        let origin = section_origin(draw.section) - camera;
        self.translucent.push(DirectPush {
            origin_rel_camera: origin.as_vec3().to_array(),
            first_quad: draw.first_quad,
            quad_count: draw.quad_count,
            gate_index: gate,
            frame_stamp: self.occ_frame_stamp,
            pad: 0,
        });
    }



    pub fn draw_translucent(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        group0: &wgpu::BindGroup,
        hdr: bool,
        draws: std::ops::Range<usize>,
    ) {
        let pipelines = self.pipelines(hdr);
        pass.set_pipeline(&pipelines.translucent);
        pass.set_bind_group(0, group0, &[]);
        pass.set_bind_group(1, self.terrain_group(), &[]);
        for push in &self.translucent[draws] {
            pass.set_immediates(0, bytemuck::bytes_of(push));
            pass.draw_mesh_tasks(push.quad_count.div_ceil(pipelines.quads.translucent), 1, 1);
        }
    }



    fn pipelines(&self, hdr: bool) -> &TerrainPipelines {
        self.hdr.as_ref().filter(|_| hdr).unwrap_or(&self.plain)
    }



    fn terrain_group(&self) -> &wgpu::BindGroup {
        &self.terrain_groups[self.occ_frame_stamp as usize % 2]
    }
}



fn visible_origin(region: &RegionSnapshot, camera: DVec3, planes: &[Vec4; 6]) -> Option<Vec3> {
    if region.count == 0 {
        return None;
    }
    let corner = DVec3::from_array(region.pos.map(f64::from)) * REGION_SIZE.as_dvec3();
    let origin = (corner - camera).as_vec3();
    in_frustum(planes, origin, REGION_SIZE).then_some(origin)
}



fn in_frustum(planes: &[Vec4; 6], origin: Vec3, size: Vec3) -> bool {
    planes.iter().all(|plane| {
        let normal = plane.truncate();
        let far = Vec3::select(normal.cmpge(Vec3::ZERO), origin + size, origin);
        normal.dot(far) + plane.w >= 0.0
    })
}



fn camera_chunk(camera: &CameraState) -> [i32; 3] {
    let eye = camera.pos + camera.eye.as_dvec3();
    (eye / 16.0).floor().as_ivec3().to_array()
}



fn facing_runs(draw: &SectionDraw, camera_chunk: [i32; 3], mut run: impl FnMut(u32, u32)) {
    let rel = std::array::from_fn(|axis| draw.section[axis] - camera_chunk[axis]);
    let mut start = draw.addr + u32::from(draw.offsets[TRANSLUCENT_SLOT]);
    let (mut run_first, mut run_len) = (start, 0);
    for (facing, &count) in QuadFacing::ALL.into_iter().zip(&draw.offsets) {
        let count = u32::from(count);
        if count == 0 {
            continue;
        }
        if facing.visible_from(rel) {
            if run_len == 0 {
                run_first = start;
            }
            run_len += count;
        } else if run_len > 0 {
            run(run_first, run_len);
            run_len = 0;
        }
        start += count;
    }
    if run_len > 0 {
        run(run_first, run_len);
    }
}



fn push_run(runs: &mut Vec<DirectPush>, origin: Vec3, first_quad: u32, quad_count: u32) {
    runs.push(DirectPush {
        origin_rel_camera: origin.to_array(),
        first_quad,
        quad_count,
        gate_index: NO_GATE,
        frame_stamp: 0,
        pad: 0,
    });
}



fn section_origin(section: [i32; 3]) -> DVec3 {
    DVec3::from_array(section.map(|v| f64::from(v) * 16.0))
}



fn region_signature(id: u32) -> u64 {
    let id = u64::from(id);
    (id + 1) * (2 * id + 31)
}



fn sort_regions_front_to_back(regions: &mut [Region]) {
    regions.sort_unstable_by_key(|region| {
        let center = region.origin + REGION_SIZE / 2.0;
        (center.length_squared().to_bits(), region.id)
    });
}



fn frame_lists(device: &wgpu::Device, capacity: u32) -> Option<(wgpu::Buffer, wgpu::Buffer)> {
    let entries = u64::from(capacity);
    Some((
        storage(
            device,
            "Meshelium occlusion list",
            entries * size_of::<OccRegion>() as u64,
        )?,
        storage(device, "Meshelium visibility masks", entries * MASK_BYTES)?,
    ))
}



fn terrain_groups(
    device: &wgpu::Device,
    pipelines: &TerrainPipelines,
    residency: &TerrainResidency,
    occlusion: &TerrainOcclusion,
    scene: &wgpu::Buffer,
    masks: &wgpu::Buffer,
) -> [wgpu::BindGroup; 2] {
    let stamps = occlusion.stamps_buffers();
    std::array::from_fn(|current| {
        let mut buffers = vec![
            (1, scene),
            (7, residency.section_records()),
            (8, masks),
            (9, &stamps[1 - current]),
            (10, &stamps[current]),
            (11, occlusion.stats_buffer()),
        ];
        buffers.extend((ARENA_BINDING..).zip(residency.arena_blocks()));
        bind_group(device, &pipelines.layout, &buffers)
    })
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn visible_buckets_join_into_runs_after_the_water() {
        let draw = SectionDraw {
            section: [3, 0, 0],
            addr: 100,
            offsets: [1, 2, 0, 4, 5, 6, 7, 10],
        };
        let runs = |camera_chunk| {
            let mut runs = Vec::new();
            facing_runs(&draw, camera_chunk, |first, count| runs.push((first, count)));
            runs
        };
        assert_eq!(runs([3, 0, 0]), [(110, 25)]);
        assert_eq!(runs([0, 0, 0]), [(111, 24)]);
        assert_eq!(runs([5, 0, 0]), [(110, 3), (117, 18)]);
        assert_eq!(runs([5, 1, 1]), [(110, 3), (128, 7)]);
    }
}
