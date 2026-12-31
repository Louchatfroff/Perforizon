// SPDX-License-Identifier: GPL-3.0-only

pub mod greedy_mesher;
pub mod layouts;
pub mod mesh_decoder;
pub mod pipelines;
pub mod quad_facing;
pub mod records;
pub mod region_store;
pub mod section_encoder;
pub mod segmented_manager;
pub mod shaders;
pub mod terrain_arena;
pub mod terrain_drawer;
pub mod terrain_occlusion;
pub mod terrain_residency;
pub mod vertex_codec;



#[cfg(test)]
mod gpu_tests;



use super::gpu_culling::Fades;
use super::pack_timing::PassTiming;
use super::surface_setup::mesh_autotune::MeshTuneConfig;
use crate::mesher::SectionMesh;
use glam::DVec3;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use terrain_drawer::TerrainDrawer;
use terrain_residency::TerrainResidency;



static ENCODING: AtomicBool = AtomicBool::new(false);



pub fn set_encoding(on: bool) {
    ENCODING.store(on, Ordering::Relaxed);
}



pub fn encoding() -> bool {
    ENCODING.load(Ordering::Relaxed)
}



pub fn encode_section(mesh: &mut SectionMesh, merge: bool) {
    thread_local! {
        static DECODED: RefCell<Vec<vertex_codec::TerrainQuad>> = const { RefCell::new(Vec::new()) };
    }
    mesh.meshelium.clear();
    mesh.meshelium_mesh = None;
    if !encoding() {
        return;
    }
    DECODED.with_borrow_mut(|quads| {
        mesh_decoder::decode_section(&mesh.solid, &mesh.translucent, None, quads);
        if merge {
            *quads = greedy_mesher::merge(std::mem::take(quads));
        }
        if !quads.is_empty() && quads.len() <= usize::from(u16::MAX) {
            mesh.meshelium_mesh = Some(section_encoder::encode_into(quads, &mut mesh.meshelium));
        }
    });
}



pub(in crate::gfx) struct MeshTerrain {
    pub drawer: TerrainDrawer,
    pub fades: Fades,
    pub config: MeshTuneConfig,
    water_runs: Vec<(bool, u32)>,
}



impl MeshTerrain {
    pub fn new(
        device: &wgpu::Device,
        device_local_bytes: Option<u64>,
        group0: &wgpu::BindGroupLayout,
        (color_format, linear_light): (wgpu::TextureFormat, bool),
        sprite_constants: &[(&str, f64)],
        has_hdr: bool,
        config: MeshTuneConfig,
    ) -> Option<Self> {
        let frame_constants = super::linear_blend::frame_constants(color_format, linear_light);
        let hdr_constants = [sprite_constants, &frame_constants].concat();
        let plain_constants =
            [sprite_constants, &[("HDR_LIGHTING", 0.0)], &frame_constants].concat();
        let ceiling = terrain_residency::arena_ceiling_bytes(device_local_bytes);
        let drawer = TerrainDrawer::new(
            device,
            group0,
            color_format,
            &plain_constants,
            has_hdr.then_some(&hdr_constants),
            TerrainResidency::new(device, ceiling)?,
        )?;
        Some(Self {
            drawer,
            fades: Fades::default(),
            config,
            water_runs: Vec::new(),
        })
    }



    pub fn take_world(&mut self, from: &mut Self) {
        self.drawer.take_residency(&mut from.drawer);
        std::mem::swap(&mut self.fades, &mut from.fades);
    }



    pub fn record_occlusion_boxes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        mut timing: Option<&mut PassTiming>,
    ) {
        let mut pass = depth_pass(encoder, depth, timing.as_deref_mut(), "Region boxes");
        self.drawer.record_region_raster(&mut pass);
        drop(pass);
        let mut pass = depth_pass(encoder, depth, timing, "Section boxes");
        self.drawer.record_section_raster(&mut pass);
    }



    pub fn begin_water(&mut self) {
        self.drawer.begin_translucent();
        self.water_runs.clear();
    }



    pub fn push_water(&mut self, id: Option<u32>, camera: DVec3) -> bool {
        let mesh = id.is_some_and(|id| self.drawer.push_translucent(id, camera));
        match self.water_runs.last_mut() {
            Some((kind, count)) if *kind == mesh => *count += 1,
            _ => self.water_runs.push((mesh, 1)),
        }
        mesh
    }



    pub fn water_runs(&self) -> &[(bool, u32)] {
        &self.water_runs
    }
}



fn depth_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    depth: &wgpu::TextureView,
    timing: Option<&mut PassTiming>,
    name: &'static str,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(name),
        timestamp_writes: timing.and_then(|t| t.writes(name)),
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}



pub fn copy_encoder<'a>(
    device: &wgpu::Device,
    copies: &'a mut Option<wgpu::CommandEncoder>,
) -> &'a mut wgpu::CommandEncoder {
    copies.get_or_insert_with(|| {
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Section uploads"),
        })
    })
}
