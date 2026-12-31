// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/vk/TerrainOcclusion.java

use super::layouts::OccPush;
use super::pipelines::{BoxDepth, OcclusionPipelines};
use super::records::SECTIONS_PER_REGION;
use crate::gfx::frame_targets;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};



pub const READBACK_LAG: i64 = 3;
const STATS_RING: usize = 8;
const STATS_BYTES: u64 = 16;



struct StatsSlot {
    buffer: wgpu::Buffer,
    frame: Option<i64>,
    mapped: Arc<AtomicBool>,
}



impl StatsSlot {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Meshelium stats readback"),
                size: STATS_BYTES,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            frame: None,
            mapped: Arc::default(),
        }
    }
}



pub enum Stats {
    Ready([u32; 4]),
    Pending,
    Missing,
}



struct Stamps {
    max_regions: u32,
    sections: [wgpu::Buffer; 2],
    region_group: wgpu::BindGroup,
    section_groups: [wgpu::BindGroup; 2],
}



pub struct TerrainOcclusion {
    device: wgpu::Device,
    pipelines: OcclusionPipelines,
    stamps: Stamps,
    stats: wgpu::Buffer,
    ring: [StatsSlot; STATS_RING],
}



impl TerrainOcclusion {
    pub fn create(
        device: &wgpu::Device,
        max_regions: u32,
        occ_list: &wgpu::Buffer,
        scene: &wgpu::Buffer,
        section_records: &wgpu::Buffer,
    ) -> Option<Self> {
        let pipelines = OcclusionPipelines::new(device, BoxDepth::Full);
        let stamps = Stamps::create(
            device,
            &pipelines,
            max_regions,
            occ_list,
            scene,
            section_records,
        )?;
        Some(Self {
            stamps,
            pipelines,
            stats: storage(device, "Meshelium stats", STATS_BYTES)?,
            ring: std::array::from_fn(|_| StatsSlot::new(device)),
            device: device.clone(),
        })
    }



    pub fn rebuild(
        &mut self,
        max_regions: u32,
        occ_list: &wgpu::Buffer,
        scene: &wgpu::Buffer,
        section_records: &wgpu::Buffer,
    ) -> bool {
        let stamps = Stamps::create(
            &self.device,
            &self.pipelines,
            max_regions,
            occ_list,
            scene,
            section_records,
        );
        match stamps {
            Some(stamps) => {
                self.stamps = stamps;
                true
            }
            None => false,
        }
    }



    pub fn max_regions(&self) -> u32 {
        self.stamps.max_regions
    }



    pub fn stamps_buffers(&self) -> &[wgpu::Buffer; 2] {
        &self.stamps.sections
    }



    pub fn stats_buffer(&self) -> &wgpu::Buffer {
        &self.stats
    }



    pub fn record_region_raster(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        draw_count: u32,
        frame_stamp: u32,
    ) {
        pass.set_pipeline(&self.pipelines.region_raster);
        pass.set_bind_group(0, &self.stamps.region_group, &[]);
        push_stamp(pass, frame_stamp);
        pass.draw_mesh_tasks(draw_count, 1, 1);
    }



    pub fn record_section_raster(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        draw_count: u32,
        frame_stamp: u32,
    ) {
        pass.set_pipeline(&self.pipelines.section_raster);
        pass.set_bind_group(
            0,
            &self.stamps.section_groups[frame_stamp as usize % 2],
            &[],
        );
        push_stamp(pass, frame_stamp);
        pass.draw_mesh_tasks(draw_count, 1, 1);
    }



    pub fn record_stats_transfer(&mut self, encoder: &mut wgpu::CommandEncoder, stats_frame: i64) {
        let slot = &mut self.ring[stats_frame as usize % STATS_RING];
        if slot.frame.is_none() {
            slot.frame = Some(stats_frame);
            encoder.copy_buffer_to_buffer(&self.stats, 0, &slot.buffer, 0, STATS_BYTES);
            let mapped = slot.mapped.clone();
            encoder.map_buffer_on_submit(&slot.buffer, wgpu::MapMode::Read, .., move |result| {
                mapped.store(result.is_ok(), Ordering::Release);
            });
        }
        encoder.clear_buffer(&self.stats, 0, None);
    }



    pub fn read_stats(&mut self, stats_frame: i64) -> Stats {
        let slot = &mut self.ring[stats_frame as usize % STATS_RING];
        if slot.frame != Some(stats_frame) {
            return Stats::Missing;
        }
        if !slot.mapped.swap(false, Ordering::Acquire) {
            return Stats::Pending;
        }
        slot.frame = None;
        let stats = slot
            .buffer
            .get_mapped_range(..)
            .map(|range| bytemuck::pod_read_unaligned(&range));
        slot.buffer.unmap();
        stats.map_or(Stats::Missing, Stats::Ready)
    }



    pub fn forget_readbacks(&mut self) {
        for slot in self.ring.iter_mut().filter(|slot| slot.frame.is_some()) {
            *slot = StatsSlot::new(&self.device);
        }
    }
}



impl Stamps {
    fn create(
        device: &wgpu::Device,
        pipelines: &OcclusionPipelines,
        max_regions: u32,
        occ_list: &wgpu::Buffer,
        scene: &wgpu::Buffer,
        section_records: &wgpu::Buffer,
    ) -> Option<Self> {
        let section_bytes = u64::from(max_regions) * SECTIONS_PER_REGION as u64 * 4;
        let sections = [
            storage(device, "Meshelium section stamps A", section_bytes)?,
            storage(device, "Meshelium section stamps B", section_bytes)?,
        ];
        let regions = storage(
            device,
            "Meshelium region stamps",
            u64::from(max_regions) * 4,
        )?;
        let region_group = bind_group(
            device,
            &pipelines.region_layout,
            &[(0, occ_list), (1, scene), (3, &regions)],
        );
        let section_groups = sections.each_ref().map(|current| {
            bind_group(
                device,
                &pipelines.section_layout,
                &[
                    (0, occ_list),
                    (1, scene),
                    (3, current),
                    (4, &regions),
                    (5, section_records),
                ],
            )
        });
        Some(Self {
            max_regions,
            sections,
            region_group,
            section_groups,
        })
    }
}



fn push_stamp(pass: &mut wgpu::RenderPass<'_>, frame_stamp: u32) {
    let push = OccPush {
        frame_stamp,
        inflate_k: 0.0,
        near_r: 0.0,
        diag_base: 0,
    };
    pass.set_immediates(0, bytemuck::bytes_of(&push));
}



pub fn storage(device: &wgpu::Device, label: &'static str, bytes: u64) -> Option<wgpu::Buffer> {
    frame_targets::buffer(
        device,
        label,
        bytes,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
    )
}



pub fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffers: &[(u32, &wgpu::Buffer)],
) -> wgpu::BindGroup {
    let entries: Vec<_> = buffers
        .iter()
        .map(|&(binding, buffer)| wgpu::BindGroupEntry {
            binding,
            resource: buffer.as_entire_binding(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Meshelium"),
        layout,
        entries: &entries,
    })
}
