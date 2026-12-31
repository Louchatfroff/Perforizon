// SPDX-License-Identifier: GPL-3.0-only

use super::layouts::{
    DirectPush, MODE_PHASE_A, MODE_PHASE_B, MesheliumScene, NO_GATE, NO_MASK, OccPush,
    OccRegion, TerrainPush, gate_index,
};
use super::mesh_decoder::decode_section;
use super::pipelines::{DEPTH_FORMAT, FEATURES, OcclusionPipelines, TerrainPipelines};
use super::records::SectionRecord;
use super::region_store::{RegionSnapshot, RegionStore, TerrainGpuHost, pos_key};
use super::section_encoder::encode_into;
use super::shaders::ARENA_BINDING;
use super::terrain_arena::TerrainArena;
use super::terrain_drawer::CameraState;
use super::{MeshTerrain, copy_encoder, greedy_mesher, shaders};
use crate::gfx::surface_setup::mesh_autotune::MeshTuneConfig;
use crate::gfx::test_gpu;
use crate::gfx::upload::Uploads;
use crate::mesher::{OPAQUE_LAYER, TerrainVertex};
use bytemuck::Zeroable;
use wgpu::util::DeviceExt;



const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SIZE: u32 = 64;
const REGIONS: u32 = 4;
const CAMERA: glam::Vec3 = glam::Vec3::new(8.0, 0.0, 8.0);
const RED: u32 = 0xFF00_00FF;
const GREEN: u32 = 0xFF00_FF00;
const BLUE: u32 = 0xFFFF_0000;



struct Records<'a>(&'a wgpu::Queue, &'a wgpu::Buffer);



impl TerrainGpuHost for Records<'_> {
    fn stage_section_records(&mut self, data: &[SectionRecord], byte_offset: u64) -> bool {
        self.0
            .write_buffer(self.1, byte_offset, bytemuck::cast_slice(data));
        true
    }



    fn fill_section_block_zero(&mut self, byte_offset: u64, bytes: u64) {
        self.0
            .write_buffer(self.1, byte_offset, &vec![0; bytes as usize]);
    }
}



fn wall(y: f32, layer: u16, color: u32) -> Vec<TerrainVertex> {
    (0..256)
        .flat_map(|i| {
            let (x, z) = ((i % 16) as f32, (i / 16) as f32);
            [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)].map(|(dx, dz)| TerrainVertex {
                pos: [x + dx, y, z + dz],
                uv: [(dx * 32768.0) as u16, (dz * 32768.0) as u16],
                layer,
                light: 0xF0F0,
                color,
            })
        })
        .collect()
}



fn white(device: &wgpu::Device, queue: &wgpu::Queue, layers: u32) -> wgpu::TextureView {
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &vec![255; layers as usize * 4],
    );
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(if layers > 1 {
            wgpu::TextureViewDimension::D2Array
        } else {
            wgpu::TextureViewDimension::D2
        }),
        ..Default::default()
    })
}



fn target(device: &wgpu::Device, format: wgpu::TextureFormat, size: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}



fn pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    color: Option<&wgpu::TextureView>,
    depth: &wgpu::TextureView,
    clear: bool,
) -> wgpu::RenderPass<'a> {
    let color = color.map(|view| wgpu::RenderPassColorAttachment {
        view,
        resolve_target: None,
        depth_slice: None,
        ops: wgpu::Operations {
            load: if clear {
                wgpu::LoadOp::Clear(wgpu::Color::BLACK)
            } else {
                wgpu::LoadOp::Load
            },
            store: wgpu::StoreOp::Store,
        },
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: color.map(Some).as_slice(),
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: if clear {
                    wgpu::LoadOp::Clear(0.0)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}



fn group(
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
        label: None,
        layout,
        entries: &entries,
    })
}



fn map(device: &wgpu::Device, buffer: &wgpu::Buffer) -> Vec<u32> {
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    bytemuck::cast_slice(&slice.get_mapped_range().unwrap()).to_vec()
}



fn view() -> (glam::Mat4, glam::Mat4) {
    (
        crate::gfx::world_projection(90.0, 1.0, 256.0),
        glam::Mat4::look_at_rh(glam::Vec3::ZERO, glam::Vec3::NEG_Y, glam::Vec3::NEG_Z),
    )
}



fn group0(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> wgpu::BindGroup {
    let (proj, view) = view();
    let mut globals = crate::gfx::Globals::zeroed();
    globals.view_proj = (proj * view).to_cols_array_2d();
    globals.fog = [1000.0, 2000.0, 1000.0, 2000.0];
    globals.filtering = [0.0, 16.0, 0.0, 0.0];
    globals.world_view = [1.0, 0.0, 0.0, 0.0];
    let globals = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&globals),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let sprites = white(device, queue, 2);
    let flat = white(device, queue, 1);
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
    crate::gfx::terrain_group(
        device,
        "Meshelium test",
        layout,
        &globals,
        &[(); 8].map(|()| sprites.clone()),
        &sampler,
        &flat,
        &sampler,
        &flat,
    )
}



fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = test_gpu::instance();
    let Some(adapter) = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN))
        .into_iter()
        .find(|adapter| adapter.features().contains(FEATURES))
    else {
        test_gpu::skip_or_fail("no Vulkan adapter with mesh shaders");
        return None;
    };
    test_gpu::request_device(
        &adapter,
        &wgpu::DeviceDescriptor {
            label: Some("Meshelium test"),
            required_features: FEATURES,
            required_limits: adapter.limits(),
            experimental_features: horizon_hdr::experimental_features(),
            ..Default::default()
        },
    )
}



struct Frame {
    phase_a: u32,
    phase_b: u32,
    pixels: Vec<u32>,
    forced_or_visible: Vec<bool>,
}



fn run(device: &wgpu::Device, queue: &wgpu::Queue, merge: bool) -> Vec<Frame> {
    let storage = |size: u64| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    };
    let mut arena = TerrainArena::new(1 << 15, 1 << 15, 3, storage);
    assert!(arena.append_block(1 << 15, |bytes| Some(storage(bytes))));
    let mut store = RegionStore::new(REGIONS);
    let sections = [[0, -1, 0], [0, -3, 0]];
    let mut translucent = (0, 0);
    let mut quads = Vec::new();
    for (i, (section, color)) in sections.into_iter().zip([RED, GREEN]).enumerate() {
        let solid = wall(8.0 - 6.0 * i as f32, OPAQUE_LAYER, color);
        let water = wall(10.0, 1, BLUE);
        decode_section(&solid, &[], if i == 0 { &water } else { &[] }, None, &mut quads);
        if merge {
            quads = greedy_mesher::merge(quads);
            assert_eq!(quads.len(), if i == 0 { 257 } else { 1 });
        }
        let mut geometry = Vec::new();
        let mesh = encode_into(&quads, &mut geometry);
        let addr = arena.alloc_quads(mesh.quad_count).unwrap();
        queue.write_buffer(
            arena.backings().nth(arena.block_of(addr)).unwrap(),
            arena.byte_offset_in_block(addr),
            bytemuck::cast_slice(&geometry),
        );
        store.add_or_replace(section, &mesh, addr, i).unwrap();
        if i == 0 {
            translucent = (addr, mesh.translucent_count());
        }
    }
    let records = storage(u64::from(REGIONS) * 8192);
    store.commit_dirty(&mut Records(queue, &records));
    let mut snapshot: Vec<RegionSnapshot> = Vec::new();
    store.snapshot_regions(&mut snapshot);
    let region = snapshot[0];
    let origin = glam::Vec3::new(
        region.pos[0] as f32 * 128.0,
        region.pos[1] as f32 * 64.0,
        region.pos[2] as f32 * 128.0,
    ) - CAMERA;

    let (proj, view) = view();
    let init = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let scene = MesheliumScene::new(proj * view, [0, 0, 0], 0, 0, [SIZE; 2]);
    let scene = init(bytemuck::bytes_of(&scene), wgpu::BufferUsages::UNIFORM);
    let list = OccRegion {
        origin: origin.extend(0.0).to_array(),
        region_id: region.id,
        section_count: region.count,
        occ_min: region.occ_min,
        occ_max: region.occ_max,
    };
    let list = init(bytemuck::bytes_of(&list), wgpu::BufferUsages::STORAGE);
    let masks = storage(u64::from(REGIONS) * 32);
    let stats = storage(16);
    let region_stamps = storage(u64::from(REGIONS) * 4);
    let stamps = [(); 2].map(|()| storage(u64::from(REGIONS) * 1024));

    let g0_layout = crate::gfx::surface_setup::mesh_shader::group0_layout(device);
    let terrain = TerrainPipelines::new(
        device,
        &g0_layout,
        COLOR,
        arena.backings().count() as u32,
        arena.block_shift(),
        &[("SPRITE_ARRAYS", 1.0), ("SPRITE_SPLIT", 2048.0)],
    );
    let occlusion = OcclusionPipelines::new(device);
    let group0 = group0(device, queue, &g0_layout);
    let color = target(device, COLOR, SIZE);
    let color_view = color.create_view(&Default::default());
    let depth_view = target(device, DEPTH_FORMAT, SIZE).create_view(&Default::default());

    let mut frames = Vec::new();
    for frame_stamp in 17..20u32 {
        let (cur, prev) = match frame_stamp % 2 {
            0 => (&stamps[0], &stamps[1]),
            _ => (&stamps[1], &stamps[0]),
        };
        let mut buffers = vec![
            (1, &scene),
            (7, &records),
            (8, &masks),
            (9, prev),
            (10, cur),
            (11, &stats),
        ];
        buffers.extend((ARENA_BINDING..).zip(arena.backings()));
        let terrain_group = group(device, &terrain.layout, &buffers);
        let region_group = group(
            device,
            &occlusion.region_layout,
            &[(0, &list), (1, &scene), (3, &region_stamps)],
        );
        let section_group = group(
            device,
            &occlusion.section_layout,
            &[
                (0, &list),
                (1, &scene),
                (3, cur),
                (4, &region_stamps),
                (5, &records),
            ],
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        let draw_phase = |encoder: &mut wgpu::CommandEncoder, vis_mode: u32| {
            let push = TerrainPush {
                origin_rel_camera: origin.to_array(),
                region_index: region.id,
                mask_slot: NO_MASK,
                vis_mode,
                frame_stamp,
                stats_flags: 1,
            };
            let clear = vis_mode == MODE_PHASE_A;
            let mut pass = pass(encoder, Some(&color_view), &depth_view, clear);
            pass.set_pipeline(&terrain.task_cull);
            pass.set_bind_group(0, &group0, &[]);
            pass.set_bind_group(1, &terrain_group, &[]);
            pass.set_immediates(0, bytemuck::bytes_of(&push));
            pass.draw_mesh_tasks(region.count.div_ceil(shaders::TASK_WG_SECTIONS), 1, 1);
        };
        draw_phase(&mut encoder, MODE_PHASE_A);
        for (pipeline, bind_group) in [
            (&occlusion.region_raster, &region_group),
            (&occlusion.section_raster, &section_group),
        ] {
            let mut pass = pass(&mut encoder, None, &depth_view, false);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            let push = OccPush {
                frame_stamp,
                ..OccPush::default()
            };
            pass.set_immediates(0, bytemuck::bytes_of(&push));
            pass.draw_mesh_tasks(1, 1, 1);
        }
        draw_phase(&mut encoder, MODE_PHASE_B);
        if frame_stamp == 19 {
            let index = store.global_section_index(sections[0], 0).unwrap();
            let draw = |gate_index, frame_stamp| DirectPush {
                origin_rel_camera: (glam::Vec3::new(0.0, -16.0, 0.0) - CAMERA).to_array(),
                first_quad: translucent.0,
                quad_count: translucent.1,
                gate_index,
                frame_stamp,
                pad: 0,
            };
            let gate = gate_index(pos_key(sections[0]) as u32, index);
            assert_ne!(gate, NO_GATE);
            let groups = translucent.1.div_ceil(terrain.quads.translucent);
            let mut pass = pass(&mut encoder, Some(&color_view), &depth_view, false);
            pass.set_pipeline(&terrain.translucent);
            pass.set_bind_group(0, &group0, &[]);
            pass.set_bind_group(1, &terrain_group, &[]);
            pass.set_scissor_rect(0, 0, SIZE / 2, SIZE);
            pass.set_immediates(0, bytemuck::bytes_of(&draw(gate, frame_stamp)));
            pass.draw_mesh_tasks(groups, 1, 1);
            pass.set_scissor_rect(SIZE / 2, 0, SIZE / 2, SIZE);
            pass.set_immediates(0, bytemuck::bytes_of(&draw(gate, frame_stamp + 1)));
            pass.draw_mesh_tasks(groups, 1, 1);
        }
        let readback = |size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let pixels = readback(u64::from(SIZE * SIZE * 4));
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &pixels,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE * 4),
                    rows_per_image: None,
                },
            },
            color.size(),
        );
        let counts = readback(16);
        encoder.copy_buffer_to_buffer(&stats, 0, &counts, 0, 16);
        encoder.clear_buffer(&stats, 0, None);
        let stamped = readback(1024);
        encoder.copy_buffer_to_buffer(cur, u64::from(region.id) * 1024, &stamped, 0, 1024);
        queue.submit([encoder.finish()]);
        let counts = map(device, &counts);
        frames.push(Frame {
            phase_a: counts[1],
            phase_b: counts[2],
            pixels: map(device, &pixels),
            forced_or_visible: map(device, &stamped)[..2]
                .iter()
                .map(|&stamp| stamp == frame_stamp)
                .collect(),
        });
    }
    frames
}



#[test]
fn two_phase_frames_draw_and_hide_on_hardware() {
    let _gpu = test_gpu::lock();
    let Some((device, queue)) = device() else {
        return;
    };
    for merge in [false, true] {
        let [first, second, third] = &run(&device, &queue, merge)[..] else {
            panic!("three frames");
        };
        assert_eq!((first.phase_a, first.phase_b), (0, 2));
        assert_eq!(first.forced_or_visible, [true, true]);
        assert_eq!((second.phase_a, second.phase_b), (2, 0));
        assert_eq!(second.forced_or_visible, [true, false]);
        assert_eq!((third.phase_a, third.phase_b), (1, 0));
        assert!(first.pixels.iter().all(|&p| p == RED));
        assert!(second.pixels.iter().all(|&p| p == RED));
        for (i, &pixel) in third.pixels.iter().enumerate() {
            let gated_out = i % SIZE as usize >= SIZE as usize / 2;
            assert_eq!(pixel, if gated_out { RED } else { BLUE }, "pixel {i}");
        }
    }
}



struct DrawerRig {
    device: wgpu::Device,
    queue: wgpu::Queue,
    terrain: MeshTerrain,
    group0: wgpu::BindGroup,
    camera: CameraState,
    color: wgpu::Texture,
    depth: wgpu::TextureView,
    uploads: Uploads,
    copies: Option<wgpu::CommandEncoder>,
    ids: Vec<u32>,
    host_water: Vec<u64>,
}



impl DrawerRig {
    fn new(camera: glam::DVec3, sections: &[([i32; 3], f32, u32)], water: &[u32]) -> Option<Self> {
        let (device, queue) = device()?;
        let layout = crate::gfx::surface_setup::mesh_shader::group0_layout(&device);
        let mut terrain = MeshTerrain::new(
            &device,
            None,
            &layout,
            (COLOR, false),
            &[("SPRITE_ARRAYS", 1.0), ("SPRITE_SPLIT", 2048.0)],
            false,
            MeshTuneConfig::default(),
        )
        .unwrap();
        let mut uploads = Uploads::new(&device);
        let mut copies = None;
        let insert = |&(section, y, color): &([i32; 3], f32, u32)| {
            let (mut quads, mut geometry) = (Vec::new(), Vec::new());
            if water.contains(&color) {
                decode_section(&[], &[], &wall(y, 1, color), None, &mut quads);
            } else {
                decode_section(&wall(y, OPAQUE_LAYER, color), &[], &[], None, &mut quads);
            }
            let mesh = encode_into(&quads, &mut geometry);
            let encoder = copy_encoder(&device, &mut copies);
            let residency = &mut terrain.drawer.residency;
            residency
                .insert(&mut uploads, encoder, section, mesh, &geometry, false)
                .unwrap()
        };
        let ids = sections.iter().map(insert).collect();
        let (proj, view) = view();
        Some(Self {
            group0: group0(&device, &queue, &layout),
            camera: CameraState {
                pos: camera,
                eye: glam::Vec3::ZERO,
                cull_matrix: proj * view,
                view_proj: proj * view,
                unjittered_view_proj: proj * view,
                jitter_phases: 1,
                extent: [SIZE; 2],
                half_res: None,
            },
            color: target(&device, COLOR, SIZE),
            depth: target(&device, DEPTH_FORMAT, SIZE).create_view(&Default::default()),
            device,
            queue,
            terrain,
            uploads,
            copies,
            ids,
            host_water: Vec::new(),
        })
    }



    fn frame(&mut self, occlusion: bool) -> Vec<u32> {
        let drawer = &mut self.terrain.drawer;
        assert!(drawer.begin_frame(&mut self.uploads, &mut self.copies, 8));
        if let Some(encoder) = self.copies.take() {
            self.uploads.finish(&encoder);
            self.queue.submit([encoder.finish()]);
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if occlusion {
            drawer.draw_occlusion_culled(&mut self.uploads, &mut encoder, &self.camera);
        } else {
            drawer.begin_visible_sections(false);
            for &id in &self.ids {
                drawer.mark_visible_section(id);
            }
            drawer.draw_visible_sections(&mut self.uploads, &mut encoder, &self.camera);
        }
        let color = self.color.create_view(&Default::default());
        let mut world = pass(&mut encoder, Some(&color), &self.depth, true);
        drawer.record_phase_a(&mut world, &self.group0, false);
        drop(world);
        if drawer.occluding() {
            self.terrain
                .record_occlusion_boxes(&mut encoder, &self.depth, None);
        }
        let drawer = &mut self.terrain.drawer;
        if drawer.phase_b() {
            let mut world = pass(&mut encoder, Some(&color), &self.depth, false);
            drawer.record_phase_b(&mut world, &self.group0, false);
        }
        drawer.record_stats_transfer(&mut encoder);
        self.terrain.begin_water(&self.camera);
        for &distance in &self.host_water {
            assert!(!self.terrain.push_water(None, distance, self.camera.pos));
        }
        self.terrain.push_gated_water(0, self.camera.pos);
        let runs = self.terrain.water_runs();
        let draws = runs
            .iter()
            .filter(|run| run.0)
            .map(|run| run.1)
            .sum::<u32>();
        if draws > 0 {
            let mut world = pass(&mut encoder, Some(&color), &self.depth, false);
            let draws = 0..draws as usize;
            let drawer = &self.terrain.drawer;
            drawer.draw_translucent(&mut world, &self.group0, false, draws);
        }
        let pixels = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(SIZE * SIZE * 4),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            self.color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &pixels,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE * 4),
                    rows_per_image: None,
                },
            },
            self.color.size(),
        );
        self.uploads.finish(&encoder);
        self.queue.submit([encoder.finish()]);
        map(&self.device, &pixels)
    }
}



#[test]
fn the_drawer_hides_a_covered_section_and_skips_phase_b_at_rest() {
    let _gpu = test_gpu::lock();
    let sections = [([0, -1, 0], 8.0, RED), ([0, -3, 0], 2.0, GREEN)];
    let Some(mut rig) = DrawerRig::new(CAMERA.as_dvec3(), &sections, &[]) else {
        return;
    };
    let center = (SIZE * (SIZE + 1) / 2) as usize;
    for _ in 0..12 {
        assert_eq!(rig.frame(true)[center], RED);
    }
    assert_eq!(rig.terrain.drawer.drawn_sections(), 1);
    assert!(rig.terrain.drawer.occluding() && !rig.terrain.drawer.phase_b());
    let covering = rig.ids.remove(0);
    rig.terrain.drawer.residency.remove(covering);
    for _ in 0..4 {
        assert_eq!(rig.frame(true)[center], GREEN);
    }
    assert_eq!(rig.frame(false)[center], GREEN);
}



#[test]
fn a_jittered_view_skips_phase_b_after_a_quiet_cycle_only() {
    let _gpu = test_gpu::lock();
    let sections = [([0, -1, 0], 8.0, RED), ([0, -3, 0], 2.0, GREEN)];
    for seen_once in [false, true] {
        let Some(mut rig) = DrawerRig::new(CAMERA.as_dvec3(), &sections, &[]) else {
            return;
        };
        let steady = rig.camera.unjittered_view_proj;
        rig.camera.jitter_phases = 8;
        let mut phase_b = Vec::new();
        for frame in 0..40 {
            let phase = frame % 8;
            let shift = glam::Vec3::X * phase as f32 / 1000.0;
            rig.camera.view_proj = if seen_once && phase == 3 {
                steady * glam::Mat4::from_translation(glam::Vec3::Y * 40.0)
            } else {
                glam::Mat4::from_translation(shift) * steady
            };
            rig.frame(true);
            phase_b.push(rig.terrain.drawer.phase_b());
        }
        assert!(phase_b[..9].iter().all(|&drawn| drawn), "{phase_b:?}");
        assert!(
            phase_b[24..].iter().all(|&drawn| drawn == seen_once),
            "{phase_b:?}"
        );
    }
}



#[test]
fn every_section_of_a_full_task_workgroup_is_drawn() {
    let _gpu = test_gpu::lock();
    let sections: Vec<_> = (0..64).map(|i| ([i / 8, -1, i % 8], 4.0, RED)).collect();
    let camera = glam::DVec3::new(64.0, 52.0, 64.0);
    let Some(mut rig) = DrawerRig::new(camera, &sections, &[]) else {
        return;
    };
    for occlusion in [false, true, true] {
        assert!(rig.frame(occlusion).iter().all(|&pixel| pixel == RED));
    }
}



#[test]
fn occlusion_frames_feed_the_water_from_the_store_far_to_near() {
    let _gpu = test_gpu::lock();
    let sections = [
        ([0, -4, 0], 2.0, RED),
        ([0, -1, 0], 8.0, BLUE),
        ([0, -3, 0], 8.0, GREEN),
        ([0, 2, 0], 8.0, GREEN),
        ([0, -2, 0], 8.0, RED | 0xFF00),
    ];
    let water = [BLUE, GREEN, RED | 0xFF00];
    let Some(mut rig) = DrawerRig::new(CAMERA.as_dvec3(), &sections, &water) else {
        return;
    };
    rig.host_water = vec![24.0f64.powi(2).to_bits()];
    let center = (SIZE * (SIZE + 1) / 2) as usize;
    for _ in 0..4 {
        assert_eq!(rig.frame(true)[center], BLUE);
        assert_eq!(rig.terrain.water_runs(), [(true, 2), (false, 1), (true, 1)]);
    }
    assert_eq!(rig.frame(false)[center], RED);
    assert_eq!(rig.terrain.water_runs(), [(false, 1)]);
}
