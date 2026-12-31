// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/host/TerrainResidency.java
//   common/src/main/java/com/deds/meshelium/vk/MesheliumTerrainGpu.java
//   common/src/main/java/com/deds/meshelium/MesheliumScaling.java
//   common/src/main/java/com/deds/meshelium/MesheliumVramState.java
//   common/src/main/java/com/deds/meshelium/vk/MeshShaderDeviceSupport.java

use super::copy_encoder;
use super::layouts::{STANDARD_ARENA_BYTES, STANDARD_RENDER_DISTANCE, Scaling};
use super::quad_facing::OFFSETS_LENGTH;
use super::records::{BYTES_PER_REGION, SectionRecord};
use super::region_store::{RegionSnapshot, RegionStore, TerrainGpuHost};
use super::section_encoder::EncodedSectionMesh;
use super::terrain_arena::{TerrainArena, permute_translucent_prefix};
use super::terrain_occlusion::storage;
use super::vertex_codec::{EncodedQuad, QUAD_STRIDE};
use crate::gfx::upload::Uploads;
use std::collections::VecDeque;
use std::time::{Duration, Instant};



const FREE_FRAME_LAG: u64 = 3;
const MIB: u64 = 1 << 20;
const ARENA_CEILING_FALLBACK_BYTES: u64 = 1 << 30;
const TRIM_QUIET: Duration = Duration::from_secs(30);
const TRIM_BUSY_BYTES: u64 = 8 * MIB;
const TRIM_FLOOR_BYTES: u64 = 16 * MIB;
const TRIM_MIN_SAVING_BYTES: u64 = 64 * MIB;
const BUDGET_SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const RESERVE_DISCRETE_BYTES: u64 = 512 * MIB;
const RESERVE_INTEGRATED_BYTES: u64 = 1024 * MIB;



pub fn arena_ceiling_bytes(device_local_bytes: Option<u64>) -> u64 {
    device_local_bytes
        .map_or(ARENA_CEILING_FALLBACK_BYTES, |heap| heap / 2 / MIB * MIB)
        .max(STANDARD_ARENA_BYTES)
}



struct VramState {
    integrated_gpu: bool,
    budget_bytes: u64,
    usage_bytes: u64,
    last_sample: Instant,
}



impl VramState {
    fn new(device: &wgpu::Device) -> Self {
        let mut state = Self {
            integrated_gpu: device.adapter_info().device_type == wgpu::DeviceType::IntegratedGpu,
            budget_bytes: 0,
            usage_bytes: 0,
            last_sample: Instant::now(),
        };
        state.refresh_memory_budget(device);
        state
    }



    fn refresh_memory_budget(&mut self, device: &wgpu::Device) {
        #[cfg(not(target_vendor = "apple"))]
        if let Some((budget, usage)) = horizon_hdr::vulkan_memory_budget(device) {
            self.budget_bytes = budget;
            self.usage_bytes = usage;
        }
        #[cfg(target_vendor = "apple")]
        let _ = device;
        self.last_sample = Instant::now();
    }



    fn headroom_bytes(&self) -> u64 {
        if self.budget_bytes == 0 {
            return u64::MAX;
        }
        let reserve = if self.integrated_gpu {
            RESERVE_INTEGRATED_BYTES
        } else {
            RESERVE_DISCRETE_BYTES
        };
        self.budget_bytes
            .saturating_sub(self.usage_bytes)
            .saturating_sub(reserve)
    }
}



struct TranslucentState {
    prefix: Vec<EncodedQuad>,
    order: Vec<u32>,
    lost: bool,
}



struct Resident {
    section: [i32; 3],
    addr: u32,
    mesh: EncodedSectionMesh,
    translucent: Option<TranslucentState>,
}



#[derive(Clone, Copy)]
pub struct TranslucentDraw {
    pub section: [i32; 3],
    pub first_quad: u32,
    pub quad_count: u32,
    pub global_section_index: Option<u32>,
}



#[derive(Clone, Copy)]
pub struct SectionDraw {
    pub section: [i32; 3],
    pub addr: u32,
    pub offsets: [u16; OFFSETS_LENGTH],
}



struct GpuHost<'a> {
    uploads: &'a mut Uploads,
    encoder: &'a mut wgpu::CommandEncoder,
    section_records: &'a wgpu::Buffer,
}



impl TerrainGpuHost for GpuHost<'_> {
    fn stage_section_records(&mut self, data: &[SectionRecord], byte_offset: u64) -> bool {
        self.uploads.buffer(
            self.encoder,
            self.section_records,
            byte_offset,
            bytemuck::cast_slice(data),
        );
        true
    }



    fn fill_section_block_zero(&mut self, byte_offset: u64, bytes: u64) {
        self.encoder
            .clear_buffer(self.section_records, byte_offset, Some(bytes));
    }
}



pub struct TerrainResidency {
    device: wgpu::Device,
    arena: TerrainArena<wgpu::Buffer>,
    arena_ceiling_bytes: u64,
    arena_max_blocks: u32,
    store: RegionStore<u32>,
    section_records: wgpu::Buffer,
    max_regions: u32,
    dispatch_capacity: u32,
    residents: Vec<Option<Resident>>,
    free_ids: Vec<u32>,
    free_epochs: VecDeque<(u64, u32)>,
    frame: u64,
    draw_epoch: u64,
    buffers_epoch: u64,
    regions: Vec<RegionSnapshot>,
    translucent_draws: Vec<TranslucentDraw>,
    vram: VramState,
    last_busy: Instant,
    staged_this_pump: u64,
    staged_since_quiet: u64,
    slot_scratch: Vec<u32>,
    order_scratch: Vec<u32>,
    prefix_scratch: Vec<EncodedQuad>,
}



impl TerrainResidency {
    pub fn new(device: &wgpu::Device, arena_ceiling_bytes: u64) -> Option<Self> {
        let limits = device.limits();
        let scaling = Scaling::compute(STANDARD_RENDER_DISTANCE, &limits, arena_ceiling_bytes);
        let first = STANDARD_ARENA_BYTES.min(scaling.arena_block_bytes);
        let block = arena_buffer(device, first)?;
        Some(Self {
            device: device.clone(),
            arena: TerrainArena::new(
                first,
                scaling.arena_block_bytes,
                scaling.arena_max_blocks as usize,
                |_| block,
            ),
            arena_ceiling_bytes,
            arena_max_blocks: scaling.arena_max_blocks,
            store: RegionStore::new(scaling.max_regions),
            section_records: records_buffer(device, scaling.max_regions)?,
            max_regions: scaling.max_regions,
            dispatch_capacity: scaling.dispatch_capacity,
            residents: Vec::new(),
            free_ids: Vec::new(),
            free_epochs: VecDeque::new(),
            frame: 0,
            draw_epoch: 0,
            buffers_epoch: 0,
            regions: Vec::new(),
            translucent_draws: Vec::new(),
            vram: VramState::new(device),
            last_busy: Instant::now(),
            staged_this_pump: 0,
            staged_since_quiet: 0,
            slot_scratch: Vec::new(),
            order_scratch: Vec::new(),
            prefix_scratch: Vec::new(),
        })
    }



    pub fn arena_max_blocks(&self) -> u32 {
        self.arena_max_blocks
    }



    pub fn arena_block_shift(&self) -> u32 {
        self.arena.block_shift()
    }



    pub fn arena_blocks(&self) -> impl Iterator<Item = &wgpu::Buffer> {
        let first = self.arena.backings().next();
        self.arena
            .backings()
            .chain(first.into_iter().cycle())
            .take(self.arena_max_blocks as usize)
    }



    pub fn section_records(&self) -> &wgpu::Buffer {
        &self.section_records
    }



    pub fn max_regions(&self) -> u32 {
        self.max_regions
    }



    pub fn dispatch_capacity(&self) -> u32 {
        self.dispatch_capacity
    }



    pub fn draw_epoch(&self) -> u64 {
        self.draw_epoch
    }



    pub fn buffers_epoch(&self) -> u64 {
        self.buffers_epoch
    }



    pub fn regions(&self) -> &[RegionSnapshot] {
        &self.regions
    }



    pub fn translucent_draws(&self) -> &[TranslucentDraw] {
        &self.translucent_draws
    }



    pub fn insert(
        &mut self,
        uploads: &mut Uploads,
        encoder: &mut wgpu::CommandEncoder,
        section: [i32; 3],
        mesh: EncodedSectionMesh,
        quads: &[EncodedQuad],
        fading: bool,
    ) -> Option<u32> {
        let addr = match self.arena.alloc_quads(mesh.quad_count) {
            Some(addr) => addr,
            None => {
                if !self.grow_arena(encoder, mesh.quad_count) {
                    return None;
                }
                self.arena.alloc_quads(mesh.quad_count)?
            }
        };
        self.stage_quads(uploads, encoder, addr, quads);
        let translucent = mesh.translucent_count();
        let resident = Resident {
            section,
            addr,
            mesh,
            translucent: (translucent > 0).then(|| TranslucentState {
                prefix: quads[..translucent as usize].to_vec(),
                order: (0..translucent).collect(),
                lost: false,
            }),
        };
        let id = match self.free_ids.pop() {
            Some(id) => {
                self.residents[id as usize] = Some(resident);
                id
            }
            None => {
                self.residents.push(Some(resident));
                self.residents.len() as u32 - 1
            }
        };
        if !fading {
            self.set_fading(id, false);
        }
        Some(id)
    }



    fn stage_quads(
        &mut self,
        uploads: &mut Uploads,
        encoder: &mut wgpu::CommandEncoder,
        addr: u32,
        quads: &[EncodedQuad],
    ) {
        let block = self.arena.block_of(addr);
        let bytes: &[u8] = bytemuck::cast_slice(quads);
        self.staged_this_pump += bytes.len() as u64;
        if let Some(target) = self.arena.backings().nth(block) {
            uploads.buffer(
                encoder,
                target,
                self.arena.byte_offset_in_block(addr),
                bytes,
            );
        }
    }



    pub fn set_fading(&mut self, id: u32, fading: bool) {
        let Some(resident) = &self.residents[id as usize] else {
            return;
        };
        if fading {
            self.store.remove(resident.section, id);
            return;
        }
        if !self.store.has_capacity_for(resident.section) {
            self.store.grow_max_regions(self.store.max_regions() * 2);
        }
        self.store
            .add_or_replace(resident.section, &resident.mesh, resident.addr, id);
    }



    pub fn remove(&mut self, id: u32) {
        let Some(resident) = self.residents[id as usize].take() else {
            return;
        };
        self.store.remove(resident.section, id);
        self.free_ids.push(id);
        self.free_epochs.push_back((self.frame, resident.addr));
    }



    pub fn clear(&mut self) {
        for id in 0..self.residents.len() as u32 {
            self.remove(id);
        }
        self.residents.clear();
        self.free_ids.clear();
    }



    pub fn on_translucent_resort(
        &mut self,
        uploads: &mut Uploads,
        encoder: &mut wgpu::CommandEncoder,
        id: u32,
        indices: &[u32],
    ) {
        let Some(resident) = &mut self.residents[id as usize] else {
            return;
        };
        let Some(state) = &mut resident.translucent else {
            return;
        };
        if indices.len() != state.order.len() * 6 {
            return;
        }
        let new_order = &mut self.order_scratch;
        new_order.clear();
        new_order.extend(indices.iter().step_by(6).map(|index| index / 4));
        if *new_order == state.order && !state.lost {
            return;
        }
        state.lost = false;
        permute_translucent_prefix(
            &mut state.prefix,
            &state.order,
            new_order,
            &mut self.slot_scratch,
            &mut self.prefix_scratch,
        );
        state.order.clone_from(new_order);
        let addr = resident.addr;
        if let Some(target) = self.arena.backings().nth(self.arena.block_of(addr)) {
            let bytes: &[u8] = bytemuck::cast_slice(&state.prefix);
            self.staged_this_pump += bytes.len() as u64;
            uploads.buffer(
                encoder,
                target,
                self.arena.byte_offset_in_block(addr),
                bytes,
            );
        }
    }



    pub fn forget_resorts(&mut self) {
        for resident in self.residents.iter_mut().flatten() {
            if let Some(state) = &mut resident.translucent {
                state.lost = true;
            }
        }
    }



    pub fn translucent_draw(&self, id: u32) -> Option<TranslucentDraw> {
        let resident = self.residents[id as usize].as_ref()?;
        Some(TranslucentDraw {
            section: resident.section,
            first_quad: resident.addr,
            quad_count: resident.mesh.translucent_count(),
            global_section_index: self.store.global_section_index(resident.section, id),
        })
    }



    pub fn resident_section(&self, id: u32) -> Option<([i32; 3], u32)> {
        let resident = self.residents[id as usize].as_ref()?;
        let index = self.store.global_section_index(resident.section, id)?;
        Some((resident.section, index))
    }



    pub fn section_draw(&self, id: u32) -> Option<SectionDraw> {
        let resident = self.residents[id as usize].as_ref()?;
        self.store.global_section_index(resident.section, id)?;
        Some(SectionDraw {
            section: resident.section,
            addr: resident.addr,
            offsets: resident.mesh.offsets,
        })
    }



    pub fn ensure_render_distance(&mut self, render_distance: u32) {
        let target = Scaling::compute(
            render_distance,
            &self.device.limits(),
            self.arena_ceiling_bytes,
        );
        self.store.grow_max_regions(target.max_regions);
        self.dispatch_capacity = self.dispatch_capacity.max(target.dispatch_capacity);
    }



    pub fn pump(
        &mut self,
        uploads: &mut Uploads,
        copies: &mut Option<wgpu::CommandEncoder>,
    ) -> bool {
        self.frame += 1;
        if self.vram.last_sample.elapsed() >= BUDGET_SAMPLE_INTERVAL {
            self.vram.refresh_memory_budget(&self.device);
        }
        self.release_expired_frees();
        self.maybe_trim_arena(copies);
        if self.store.max_regions() > self.max_regions && !self.grow_records(copies) {
            return false;
        }
        if self.store.dirty_region_count() > 0 {
            self.store.commit_dirty(&mut GpuHost {
                uploads,
                encoder: copy_encoder(&self.device, copies),
                section_records: &self.section_records,
            });
            self.store.snapshot_regions(&mut self.regions);
            self.snapshot_translucent_draws();
            self.draw_epoch += 1;
        }
        true
    }



    fn snapshot_translucent_draws(&mut self) {
        let mut draws = std::mem::take(&mut self.translucent_draws);
        draws.clear();
        draws.extend(
            (0..self.residents.len() as u32)
                .filter_map(|id| self.translucent_draw(id))
                .filter(|draw| draw.quad_count > 0 && draw.global_section_index.is_some()),
        );
        self.translucent_draws = draws;
    }



    fn release_expired_frees(&mut self) {
        while let Some(&(frame, addr)) = self.free_epochs.front()
            && frame + FREE_FRAME_LAG <= self.frame
        {
            self.free_epochs.pop_front();
            self.arena.free(addr);
        }
        self.arena.release_pending();
    }



    fn grow_records(&mut self, copies: &mut Option<wgpu::CommandEncoder>) -> bool {
        let max_regions = self.store.max_regions();
        let Some(records) = records_buffer(&self.device, max_regions) else {
            return false;
        };
        let bytes = u64::from(self.max_regions) * BYTES_PER_REGION;
        copy_encoder(&self.device, copies).copy_buffer_to_buffer(
            &self.section_records,
            0,
            &records,
            0,
            bytes,
        );
        self.section_records = records;
        self.max_regions = max_regions;
        self.draw_epoch += 1;
        self.buffers_epoch += 1;
        true
    }



    fn grow_arena(&mut self, encoder: &mut wgpu::CommandEncoder, quad_count: u32) -> bool {
        let ceiling = self.arena_ceiling_bytes;
        let current = self.arena.memory_bytes();
        if current >= ceiling {
            return false;
        }
        let needed = u64::from(quad_count) * u64::from(QUAD_STRIDE);
        let block_bytes = self.arena.block_bytes();
        let last_block = self.arena.last_block_bytes();
        if last_block < block_bytes {
            let target = (last_block + last_block / 2)
                .max(last_block + needed)
                .next_multiple_of(MIB)
                .min(block_bytes)
                .min(last_block + (ceiling - current));
            if target > last_block
                && let Some(grown) = self.copied_last_block(encoder, target)
            {
                self.arena.grow(target, grown);
                self.draw_epoch += 1;
                self.buffers_epoch += 1;
                return true;
            }
        }
        let append_bytes = block_bytes.min(ceiling - current) / MIB * MIB;
        if append_bytes < needed || append_bytes == 0 {
            return false;
        }
        if self.vram.headroom_bytes() < append_bytes {
            return false;
        }
        let device = &self.device;
        if !self
            .arena
            .append_block(append_bytes, |bytes| arena_buffer(device, bytes))
        {
            return false;
        }
        self.draw_epoch += 1;
        self.buffers_epoch += 1;
        true
    }



    fn copied_last_block(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        bytes: u64,
    ) -> Option<wgpu::Buffer> {
        let block = arena_buffer(&self.device, bytes)?;
        let extent = self.arena.last_block_extent_bytes();
        let old = self.arena.backings().last()?;
        if extent > 0 {
            encoder.copy_buffer_to_buffer(old, 0, &block, 0, extent);
        }
        Some(block)
    }



    fn maybe_trim_arena(&mut self, copies: &mut Option<wgpu::CommandEncoder>) {
        let now = Instant::now();
        let staged_this_pump = std::mem::take(&mut self.staged_this_pump);
        self.staged_since_quiet += staged_this_pump;
        if self.staged_since_quiet > TRIM_BUSY_BYTES {
            self.last_busy = now;
            self.staged_since_quiet = 0;
        }
        if staged_this_pump > 0 || now.duration_since(self.last_busy) < TRIM_QUIET {
            return;
        }
        let target = self
            .arena
            .last_block_extent_bytes()
            .max(TRIM_FLOOR_BYTES)
            .next_multiple_of(MIB);
        if self.arena.last_block_bytes().saturating_sub(target) < TRIM_MIN_SAVING_BYTES {
            return;
        }
        let encoder = copy_encoder(&self.device, copies);
        let Some(trimmed) = self.copied_last_block(encoder, target) else {
            self.last_busy = now;
            return;
        };
        self.arena.shrink_last_block(target, trimmed);
        self.draw_epoch += 1;
        self.buffers_epoch += 1;
    }
}



fn arena_buffer(device: &wgpu::Device, bytes: u64) -> Option<wgpu::Buffer> {
    storage(device, "Meshelium terrain arena", bytes)
}



fn records_buffer(device: &wgpu::Device, max_regions: u32) -> Option<wgpu::Buffer> {
    let bytes = u64::from(max_regions) * BYTES_PER_REGION;
    if bytes > device.limits().max_storage_buffer_binding_size {
        return None;
    }
    storage(device, "Meshelium section records", bytes)
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn headroom_keeps_the_reserve_and_an_unknown_budget_refuses_nothing() {
        let headroom = |integrated_gpu, budget, usage| {
            VramState {
                integrated_gpu,
                budget_bytes: budget * MIB,
                usage_bytes: usage * MIB,
                last_sample: Instant::now(),
            }
            .headroom_bytes()
        };
        assert_eq!(headroom(false, 0, 0), u64::MAX);
        assert_eq!(headroom(false, 7000, 4000), 2488 * MIB);
        assert_eq!(headroom(true, 7000, 4000), 1976 * MIB);
        assert_eq!(headroom(false, 7000, 6600), 0);
        assert_eq!(headroom(false, 7000, 8000), 0);
    }
}
