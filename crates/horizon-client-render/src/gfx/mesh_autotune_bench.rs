//! On-device GPU micro-benchmark for [`super::resolve_mesh_tune`]: `gfx::meshelium`'s own drawer
//! against the per-section MDI pipeline on one 256-section scene over near, mid and far
//! distances, alternating which goes first at steady boost clocks.

use std::time::Instant;

use super::{BenchmarkReport, CALIBRATION_TIMEOUT, MeshTuneConfig, TuneRequest};
use crate::gfx::meshelium::terrain_drawer::CameraState;
use crate::gfx::meshelium::vertex_codec::EncodedQuad;
use crate::gfx::meshelium::{MeshTerrain, mesh_decoder, section_encoder};
use crate::gfx::upload::Uploads;
use crate::mesher::{TerrainVertex, packed};
use glam::{DVec3, Mat4, Vec3};

const WARMUP_ITERS: usize = 2;
const TIMED_ITERS: usize = 6;
/// `Globals::view_origin`'s w for a 720 line view at the default field of view.
const MERGED_SPREAD: f32 = 1.0 / 4096.0;
const BENCH_SECTIONS: usize = 256;
const SECTION_QUAD_PATTERN: [usize; 4] = [256, 512, 1024, 2048];
const MAX_SECTION_QUADS: usize = 2048;
/// The left half of the view, one section deep: what the occlusion passes are measured behind.
const WALL_QUADS: usize = 256;

/// Synthetic multi-distance packed terrain fixture shared by the MDI and mesh runs.
struct BenchScene {
    width: u32,
    height: u32,
    vp: Mat4,
    draw_args: Vec<(u32, i32, u32)>,
    group0_bg: wgpu::BindGroup,
    group1_bg: wgpu::BindGroup,
    origins_buf: wgpu::Buffer,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
}

struct TimestampRing {
    query_set: wgpu::QuerySet,
    resolve_buf: wgpu::Buffer,
    readback_buf: wgpu::Buffer,
    query_count: u32,
    query_bytes: u64,
    ts_period: f64,
}

struct MdiResources<'a> {
    pipeline: &'a wgpu::RenderPipeline,
    sec_index_buf: wgpu::Buffer,
    indirect_buf: Option<wgpu::Buffer>,
}

/// The scene's sections, rows of 16 going away from the camera at the origin, with their quads.
pub(super) fn sections() -> impl Iterator<Item = ([i32; 3], usize)> {
    (0..BENCH_SECTIONS).map(|sec| {
        let (row, col) = ((sec / 16) as i32, (sec % 16) as i32 - 8);
        let hill = ((sec as f32) * 0.73).sin().round() as i32;
        let section = [col * (1 + row / 6), -2 - row / 3 + hill, -3 - row * 2];
        (
            section,
            SECTION_QUAD_PATTERN[sec % SECTION_QUAD_PATTERN.len()],
        )
    })
}

/// Quad `q` of a section: +Y tops and +Z sides by turns, a full block each.
fn section_quad(q: usize) -> [u32; 6] {
    let [bx, bz, by] = [q & 15, (q >> 4) & 15, (q >> 8) & 15].map(|v| v as u32);
    quad_record([bx, by, bz], if q & 1 == 0 { 2 } else { 1 })
}

/// Quad `q` of a wall section: its whole +Z side.
fn wall_quad(q: usize) -> [u32; 6] {
    quad_record([(q & 15) as u32, (q >> 4) as u32, 15], 2)
}

fn quad_record([bx, by, bz]: [u32; 3], axis: u32) -> [u32; 6] {
    let orient = bx | (by << 4) | (bz << 8) | (axis << 12) | (1 << 14);
    [
        u32::MAX,
        u32::MAX,
        (16 << 6) | (16 << 18) | (0b11_10_00_01 << 24),
        0x0fff_0000 | u32::from(crate::mesher::OPAQUE_LAYER),
        0x00ff_ffff,
        0x0000_0fff | (orient << 12),
    ]
}

/// Computes the median of `samples` (returns `None` when empty).
pub(super) fn median_u64(samples: &mut [u64]) -> Option<u64> {
    if samples.is_empty() {
        return None;
    }
    samples.sort_unstable();
    Some(samples[samples.len() / 2])
}

/// Polls `device` until `submission` completes or `deadline` expires.
fn poll_before_deadline(
    device: &wgpu::Device,
    submission: Option<wgpu::SubmissionIndex>,
    deadline: Instant,
) -> bool {
    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
        return false;
    };
    device
        .poll(wgpu::PollType::Wait {
            submission_index: submission,
            timeout: Some(remaining),
        })
        .is_ok()
}

/// Reads back `pair_count` `(begin, end)` timestamp pairs from `ring.readback_buf` before
/// `deadline` and returns all valid positive GPU durations in nanoseconds.
fn read_gpu_samples_ns(
    device: &wgpu::Device,
    submission: Option<wgpu::SubmissionIndex>,
    ring: &TimestampRing,
    pair_count: usize,
    deadline: Instant,
    label: &str,
) -> Option<Vec<u64>> {
    let slice = ring.readback_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    if !poll_before_deadline(device, submission, deadline) {
        log::warn!(
            "Horizon mesh autotune: timed pass poll timed out for {label} after {}s",
            CALIBRATION_TIMEOUT.as_secs()
        );
        return None;
    }
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .unwrap_or_default();
    match rx.recv_timeout(remaining) {
        Ok(Ok(())) => {
            let samples = slice.get_mapped_range().ok().and_then(|data| {
                let raw: Vec<u64> = data
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .copied()
                    .map(u64::from_le_bytes)
                    .collect();
                drop(data);
                let out: Vec<u64> = (0..pair_count)
                    .filter_map(|i| {
                        let s = raw.get(i * 2).copied()?;
                        let e = raw.get(i * 2 + 1).copied()?;
                        (e > s).then(|| ((e - s) as f64 * ring.ts_period).round() as u64)
                    })
                    .collect();
                (!out.is_empty()).then_some(out)
            });
            ring.readback_buf.unmap();
            samples
        }
        Ok(Err(err)) => {
            log::warn!("Horizon mesh autotune: timestamp readback map failed for {label}: {err}");
            None
        }
        Err(_) => {
            log::warn!(
                "Horizon mesh autotune: timestamp readback timed out for {label} after {}s",
                CALIBRATION_TIMEOUT.as_secs()
            );
            None
        }
    }
}

fn build_scene(req: &TuneRequest<'_>) -> BenchScene {
    let device = req.device;
    let queue = req.queue;
    let max_tex = device.limits().max_texture_dimension_2d;
    let (width, height) = if max_tex >= 2048 {
        (1920u32, 1080u32)
    } else {
        (1280u32, 720u32)
    };

    let mut arena_words: Vec<[u32; 6]> = Vec::new();
    let mut block_slots: Vec<u32> = Vec::new();
    let mut slot_origins: Vec<[f32; 4]> = Vec::with_capacity(BENCH_SECTIONS);
    let mut draw_args = Vec::with_capacity(BENCH_SECTIONS);
    for (sec, (section, quads)) in sections().enumerate() {
        let base = packed::PACKED_BASE + arena_words.len() as u32 * 4;
        draw_args.push((quads as u32 * 6, base as i32, sec as u32));
        block_slots.extend(std::iter::repeat_n(sec as u32, quads >> 6));
        let [x, y, z] = section.map(|v| v as f32 * 16.0);
        slot_origins.push([x, y, z, 1.0]);
        arena_words.extend((0..quads).map(section_quad));
    }

    let arena_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Mesh autotune arena"),
        size: std::mem::size_of_val(&arena_words[..]) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&arena_buf, 0, bytemuck::cast_slice(&arena_words));

    let block_slots_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Mesh autotune block_slots"),
        size: (block_slots.len() * std::mem::size_of::<u32>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&block_slots_buf, 0, bytemuck::cast_slice(&block_slots));

    let origins_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Mesh autotune slot_origins"),
        size: (slot_origins.len() * std::mem::size_of::<[f32; 4]>()) as u64,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::VERTEX
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&origins_buf, 0, bytemuck::cast_slice(&slot_origins));

    let aspect = width as f32 / height as f32;
    let proj = Mat4::perspective_infinite_reverse_rh(70.0_f32.to_radians(), aspect, 0.05);
    let view = Mat4::look_at_rh(Vec3::ZERO, Vec3::new(0.0, -0.30, -1.0).normalize(), Vec3::Y);
    let vp = proj * view;
    let globals = crate::gfx::Globals {
        view_proj: vp.to_cols_array_2d(),
        fog_color: [0.5, 0.7, 1.0, 1.0],
        fog: [0.0, 1e6, 0.0, 1e6],
        sky_color: [0.5, 0.7, 1.0, 1.0],
        misc: [0.0, 0.0, aspect, 0.7],
        inverse_view: view.inverse().to_cols_array_2d(),
        sunrise: [0.0; 4],
        sun: [0.0, 1.0, 0.0, 0.0],
        fog_ends: [1e6, 1e6, 0.0, 0.0],
        end_portal_sprites: [[0.0; 4]; 2],
        time: [0.0; 4],
        crumbling_sprite: [0.0; 4],
        outline_params: [0.0; 4],
        dynamic_lights: [[0.0; 4]; 16],
        colored_lights: [[[0.0; 4]; 2]; 16],
        colored_count: [0; 4],
        emissive_layers: [[0; 4]; 128],
        emissive_count: [0; 4],
        sunrise_fan: [[0.0; 4]; 32],
        filtering: [0.0, 16.0, 0.0, 4.0],
        hdr_light: [0.0; 4],
        hdr_settings: [0.0; 4],
        view_origin: [0.0, 0.0, 0.0, MERGED_SPREAD],
        world_view: [0.0; 4],
        world_warp: crate::gfx::WorldWarp::uniform(None),
    };
    let globals_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Mesh autotune globals"),
        size: std::mem::size_of::<crate::gfx::Globals>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&globals_buf, 0, bytemuck::bytes_of(&globals));

    let sprite_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Mesh autotune sprite"),
        size: wgpu::Extent3d {
            width: 16,
            height: 16,
            depth_or_array_layers: 2,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let sprite_views: Vec<wgpu::TextureView> = (0..crate::gfx::bound_sprite_arrays())
        .map(|_| {
            sprite_tex.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        })
        .collect();
    let light_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Mesh autotune lightmap"),
        size: wgpu::Extent3d {
            width: 16,
            height: 16,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let light_view = light_tex.create_view(&Default::default());
    let thresh_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Mesh autotune thresholds"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let thresh_view = thresh_tex.create_view(&Default::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());

    let group0_bg = crate::gfx::terrain_group(
        device,
        "Mesh autotune group 0",
        req.group0,
        &globals_buf,
        &sprite_views,
        &sampler,
        &light_view,
        &sampler,
        &thresh_view,
    );
    let group1_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Mesh autotune group 1"),
        layout: req.group1,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: block_slots_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: origins_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: crate::gfx::flat::ARENA_BINDING,
                resource: arena_buf.as_entire_binding(),
            },
        ],
    });

    let color_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Mesh autotune color"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: req.color_cfg.0,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let color_view = color_tex.create_view(&Default::default());
    let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Mesh autotune depth"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let depth_view = depth_tex.create_view(&Default::default());

    BenchScene {
        width,
        height,
        vp,
        draw_args,
        group0_bg,
        group1_bg,
        origins_buf,
        color_view,
        depth_view,
    }
}

fn build_mdi_resources<'a>(req: &TuneRequest<'a>, scene: &BenchScene) -> Option<MdiResources<'a>> {
    let pipeline = req.mdi_pipeline?;
    let device = req.device;
    let queue = req.queue;

    let mut sec_indices: Vec<u32> = Vec::with_capacity(MAX_SECTION_QUADS * 6);
    for q in 0..MAX_SECTION_QUADS as u32 {
        let v = q * 4;
        sec_indices.extend_from_slice(&[v, v + 1, v + 2, v + 2, v + 3, v]);
    }
    let sec_index_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Mesh autotune per-section MDI indices"),
        size: (sec_indices.len() * std::mem::size_of::<u32>()) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&sec_index_buf, 0, bytemuck::cast_slice(&sec_indices));

    let indirect_buf = req.multi_draw.then(|| {
        let args: Vec<[u32; 5]> = scene
            .draw_args
            .iter()
            .map(|&(idx_count, base_v, sec)| [idx_count, 1, 0, base_v as u32, sec])
            .collect();
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Mesh autotune MDI indirect args"),
            size: (args.len() * std::mem::size_of::<[u32; 5]>()) as u64,
            usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buf, 0, bytemuck::cast_slice(&args));
        buf
    });

    Some(MdiResources {
        pipeline,
        sec_index_buf,
        indirect_buf,
    })
}

fn world_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    scene: &BenchScene,
    clear: bool,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) -> wgpu::RenderPass<'e> {
    let (color, depth) = if clear {
        (
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            wgpu::LoadOp::Clear(0.0),
        )
    } else {
        (wgpu::LoadOp::Load, wgpu::LoadOp::Load)
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Mesh autotune pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &scene.color_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: color,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &scene.depth_view,
            depth_ops: Some(wgpu::Operations {
                load: depth,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes,
        ..Default::default()
    })
}

impl TimestampRing {
    /// The writes of sample `i`'s first (`begin`) and last (`end`) pass.
    fn writes(
        &self,
        i: Option<usize>,
        begin: bool,
        end: bool,
    ) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let at = i? as u32 * 2;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.query_set,
            beginning_of_pass_write_index: begin.then_some(at),
            end_of_pass_write_index: end.then_some(at + 1),
        })
    }
}

/// `MeshTerrain` with the scene's sections, drawn as `Renderer::draw_frame` does.
struct MeshBench {
    terrain: MeshTerrain,
    uploads: Uploads,
    ids: Vec<u32>,
    frame: u32,
}

impl MeshBench {
    fn new(req: &TuneRequest<'_>) -> Option<Self> {
        let mut bench = Self {
            terrain: req.terrain(false, MeshTuneConfig::default())?,
            uploads: Uploads::new(req.device),
            ids: Vec::with_capacity(BENCH_SECTIONS),
            frame: 0,
        };
        let mut encoder = req
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Mesh autotune sections"),
            });
        for (section, quads) in sections() {
            let id = bench.insert(&mut encoder, section, (0..quads).map(section_quad))?;
            bench.ids.push(id);
        }
        for (x, y) in (-3..0).flat_map(|x| (-3..3).map(move |y| (x, y))) {
            let quads = (0..WALL_QUADS).map(wall_quad);
            let id = bench.insert(&mut encoder, [x, y, -2], quads)?;
            bench.ids.push(id);
        }
        bench.uploads.finish(&encoder);
        req.queue.submit(Some(encoder.finish()));
        Some(bench)
    }

    fn insert(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        section: [i32; 3],
        records: impl Iterator<Item = [u32; 6]>,
    ) -> Option<u32> {
        let vertices: Vec<TerrainVertex> = records
            .flat_map(|record| {
                std::array::from_fn::<_, 4, _>(|i| packed::packed_vertex(&record, i))
            })
            .collect();
        let mut quads = Vec::new();
        mesh_decoder::decode_section(&vertices, &[], &[], None, &mut quads);
        let mut encoded: Vec<EncodedQuad> = Vec::new();
        let mesh = section_encoder::encode_into(&quads, &mut encoded);
        let residency = &mut self.terrain.drawer.residency;
        residency.insert(&mut self.uploads, encoder, section, mesh, &encoded, false)
    }

    fn remove_wall(&mut self) {
        for id in self.ids.drain(BENCH_SECTIONS..) {
            self.terrain.drawer.residency.remove(id);
        }
    }

    /// Commits the section records. False where their tables have no room.
    fn commit(&mut self, req: &TuneRequest<'_>) -> bool {
        let mut copies = None;
        let drawer = &mut self.terrain.drawer;
        let ready = drawer.begin_frame(&mut self.uploads, &mut copies, 64);
        if let Some(encoder) = copies {
            self.uploads.finish(&encoder);
            req.queue.submit(Some(encoder.finish()));
        }
        ready
    }

    /// One frame, its view nudged by turns, so phase B is never skipped as at rest.
    fn draw(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &BenchScene,
        ring: &TimestampRing,
        i: Option<usize>,
    ) {
        self.frame += 1;
        let nudge = (self.frame % 2) as f32 / scene.width as f32;
        let view_proj = Mat4::from_translation(Vec3::X * nudge) * scene.vp;
        let camera = CameraState {
            pos: DVec3::ZERO,
            eye: Vec3::ZERO,
            cull_matrix: scene.vp,
            view_proj,
            unjittered_view_proj: view_proj,
            jitter_phases: 1,
            extent: [scene.width, scene.height],
            half_res: None,
        };
        let occlusion = self.terrain.config.occlusion;
        let drawer = &mut self.terrain.drawer;
        if occlusion {
            drawer.draw_occlusion_culled(&mut self.uploads, encoder, &camera);
        } else {
            drawer.begin_visible_sections(false);
            for &id in &self.ids {
                drawer.mark_visible_section(id);
            }
            drawer.draw_visible_sections(&mut self.uploads, encoder, &camera);
        }
        let mut pass = world_pass(encoder, scene, true, ring.writes(i, true, !occlusion));
        self.terrain
            .drawer
            .record_phase_a(&mut pass, &scene.group0_bg, false);
        drop(pass);
        if occlusion {
            self.terrain
                .record_occlusion_boxes(encoder, &scene.depth_view, None);
            let mut pass = world_pass(encoder, scene, false, ring.writes(i, false, true));
            self.terrain
                .drawer
                .record_phase_b(&mut pass, &scene.group0_bg, false);
            drop(pass);
            self.terrain.drawer.record_stats_transfer(encoder);
        }
    }

    fn samples(
        &mut self,
        req: &TuneRequest<'_>,
        scene: &BenchScene,
        ring: &TimestampRing,
        deadline: Instant,
    ) -> Vec<u64> {
        let label = self.terrain.config.tag();
        time_samples(req, ring, deadline, label, |encoder, i| match i {
            Iteration::Frame(i) => self.draw(encoder, scene, ring, i),
            Iteration::Done => self.uploads.finish(encoder),
        })
    }
}

enum Iteration {
    Frame(Option<usize>),
    Done,
}

fn draw_mdi_pass(
    encoder: &mut wgpu::CommandEncoder,
    scene: &BenchScene,
    mdi: &MdiResources<'_>,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) {
    let mut pass = world_pass(encoder, scene, true, timestamp_writes);
    pass.set_pipeline(mdi.pipeline);
    pass.set_bind_group(0, &scene.group0_bg, &[]);
    pass.set_bind_group(1, &scene.group1_bg, &[]);
    pass.set_vertex_buffer(1, scene.origins_buf.slice(..));
    pass.set_index_buffer(mdi.sec_index_buf.slice(..), wgpu::IndexFormat::Uint32);
    if let Some(ref indirect) = mdi.indirect_buf {
        pass.multi_draw_indexed_indirect(indirect, 0, scene.draw_args.len() as u32);
    } else {
        for &(idx_count, base_v, sec) in &scene.draw_args {
            pass.draw_indexed(0..idx_count, base_v, sec..sec + 1);
        }
    }
}

/// Holds GPU work for about 120 ms so dynamic P-states settle before any timed pass.
fn warm_gpu_clocks(
    req: &TuneRequest<'_>,
    scene: &BenchScene,
    ring: &TimestampRing,
    mesh: &mut MeshBench,
    deadline: Instant,
) -> bool {
    const MIN_RAMP_TIME: std::time::Duration = std::time::Duration::from_millis(120);
    const MAX_RAMP_BATCHES: usize = 16;
    let ramp_start = Instant::now();
    for batch in 0..MAX_RAMP_BATCHES {
        if mesh.samples(req, scene, ring, deadline).is_empty() && Instant::now() >= deadline {
            return false;
        }
        if batch >= 2 && ramp_start.elapsed() >= MIN_RAMP_TIME {
            break;
        }
    }
    true
}

/// Records `WARMUP_ITERS` untimed and `TIMED_ITERS` timed frames and returns the valid GPU
/// durations in nanoseconds.
fn time_samples(
    req: &TuneRequest<'_>,
    ring: &TimestampRing,
    deadline: Instant,
    label: &str,
    mut step: impl FnMut(&mut wgpu::CommandEncoder, Iteration),
) -> Vec<u64> {
    if Instant::now() >= deadline {
        return Vec::new();
    }
    let mut enc = req
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(label) });
    for _ in 0..WARMUP_ITERS {
        step(&mut enc, Iteration::Frame(None));
    }
    for i in 0..TIMED_ITERS {
        step(&mut enc, Iteration::Frame(Some(i)));
    }
    enc.resolve_query_set(&ring.query_set, 0..ring.query_count, &ring.resolve_buf, 0);
    enc.copy_buffer_to_buffer(
        &ring.resolve_buf,
        0,
        &ring.readback_buf,
        0,
        ring.query_bytes,
    );
    step(&mut enc, Iteration::Done);
    let sub = req.queue.submit(Some(enc.finish()));
    read_gpu_samples_ns(req.device, sub, ring, TIMED_ITERS, deadline, label).unwrap_or_default()
}

/// Times the occlusion passes on and off behind the wall, then the winner against MDI on the
/// open scene, all before one shared deadline.
pub(super) fn benchmark(req: &TuneRequest<'_>) -> BenchmarkReport {
    let device = req.device;
    let ts_period = f64::from(req.queue.get_timestamp_period());
    let mut report = BenchmarkReport::default();
    if !ts_period.is_finite() || ts_period <= 0.0 {
        log::warn!(
            "Horizon terrain autotune: invalid timestamp period ({ts_period}); skipping calibration"
        );
        return report;
    }

    let deadline = Instant::now() + CALIBRATION_TIMEOUT;
    let scene = build_scene(req);
    let query_count = (TIMED_ITERS * 2) as u32;
    let query_bytes = u64::from(query_count) * 8;
    let ring = TimestampRing {
        query_set: device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("Mesh autotune timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: query_count,
        }),
        resolve_buf: device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Mesh autotune query resolve"),
            size: query_bytes,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        }),
        readback_buf: device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Mesh autotune query readback"),
            size: query_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        }),
        query_count,
        query_bytes,
        ts_period,
    };

    let mdi = build_mdi_resources(req, &scene);
    let Some(mut mesh) = MeshBench::new(req) else {
        log::warn!("Horizon terrain autotune: no video memory for the mesh terrain tables");
        return report;
    };
    if !mesh.commit(req) || !warm_gpu_clocks(req, &scene, &ring, &mut mesh, deadline) {
        log::warn!("Horizon terrain autotune: warmup failed; falling back");
        return report;
    }

    let (mut on, mut off) = (Vec::new(), Vec::new());
    for occlusion in [false, true, true, false] {
        mesh.terrain.config.occlusion = occlusion;
        let samples = mesh.samples(req, &scene, &ring, deadline);
        if occlusion { &mut on } else { &mut off }.extend(samples);
    }
    report.timings.occlusion_on = median_u64(&mut on);
    report.timings.occlusion_off = median_u64(&mut off);
    mesh.terrain.config.occlusion =
        super::choose_occlusion(report.timings.occlusion_on, report.timings.occlusion_off);

    mesh.remove_wall();
    if !mesh.commit(req) {
        return report;
    }
    let (mut mdi_samples, mut mesh_samples) = (Vec::new(), Vec::new());
    for mesh_slot in [false, true, true, false, true, false] {
        if mesh_slot {
            mesh_samples.extend(mesh.samples(req, &scene, &ring, deadline));
        } else if let Some(mdi) = &mdi {
            mdi_samples.extend(time_samples(req, &ring, deadline, "mdi", |encoder, i| {
                if let Iteration::Frame(i) = i {
                    draw_mdi_pass(encoder, &scene, mdi, ring.writes(i, true, true));
                }
            }));
        }
    }
    report.shootout_complete = Instant::now() < deadline;
    report.timings.mdi = median_u64(&mut mdi_samples);
    report.timings.mesh = median_u64(&mut mesh_samples);
    report
}
