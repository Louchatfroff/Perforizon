// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce and the Gnetum contributors
// Translated from https://github.com/decce6/Gnetum
// commit 193b2c07c1760241a13e0a003ac9393e97d8beea:
// src/main/java/me/decce/gnetum/Framebuffers.java
// src/main/java/me/decce/gnetum/FramebufferBlitter.java
// src/main/java/me/decce/gnetum/GpuTimer.java
use super::{HudSurfaces, Renderer, frame_targets, hud_coverage, pack_timing};
use crate::gnetum::Finish;
use crate::gnetum::auto_disable::{GpuSamples, PAIRS};
use smallvec::SmallVec;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;



const RESOLVE_STRIDE: u64 = wgpu::QUERY_RESOLVE_BUFFER_ALIGNMENT;
const FRAME_PAIRS: usize = 3;
const READBACKS: usize = 8;

const FREE: u8 = 0;
const PENDING: u8 = 1;
const MAPPED: u8 = 2;
const FAILED: u8 = 3;

struct Readback {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    pairs: SmallVec<[u8; FRAME_PAIRS]>,
}

struct GpuTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readbacks: Vec<Readback>,
    written: SmallVec<[u8; FRAME_PAIRS]>,
    elapsed: Vec<(u8, f64)>,
    period: f64,
}

impl GpuTimer {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
        {
            log::info!("GPU timestamps are not supported, measuring CPU time only");
            return None;
        }
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Gnetum timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: 2 * PAIRS as u32,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Gnetum timestamp resolve"),
                size: RESOLVE_STRIDE * FRAME_PAIRS as u64,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            readbacks: (0..READBACKS)
                .map(|_| Readback {
                    buffer: device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("Gnetum timestamp readback"),
                        size: 16 * FRAME_PAIRS as u64,
                        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    state: Arc::new(AtomicU8::new(FREE)),
                    pairs: SmallVec::new(),
                })
                .collect(),
            written: SmallVec::new(),
            elapsed: Vec::with_capacity(PAIRS),
            period: f64::from(queue.get_timestamp_period()),
        })
    }

    fn write(&mut self, encoder: &mut wgpu::CommandEncoder, pair: Option<u8>, end: bool) {
        let Some(pair) = pair else { return };
        encoder.write_timestamp(&self.queries, 2 * u32::from(pair) + u32::from(end));
        if end {
            self.written.push(pair);
        }
    }

    fn read(&mut self) {
        for readback in &mut self.readbacks {
            if readback.state.load(Ordering::Acquire) != MAPPED {
                continue;
            }
            {
                let Ok(data) = readback.buffer.slice(..).get_mapped_range() else {
                    readback.state.store(FAILED, Ordering::Release);
                    continue;
                };
                for (i, pair) in readback.pairs.drain(..).enumerate() {
                    let stamps: [u64; 2] =
                        bytemuck::pod_read_unaligned(&data[i * 16..i * 16 + 16]);
                    let ticks = stamps[1] as i64 - stamps[0] as i64;
                    self.elapsed.push((pair, ticks as f64 * self.period));
                }
            }
            readback.buffer.unmap();
            readback.state.store(FREE, Ordering::Release);
        }
    }

    fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.written.is_empty() {
            return;
        }
        let free = self
            .readbacks
            .iter_mut()
            .find(|readback| readback.state.load(Ordering::Acquire) == FREE);
        let Some(readback) = free else {
            self.elapsed
                .extend(self.written.drain(..).map(|pair| (pair, -1.0)));
            return;
        };
        for (i, pair) in self.written.iter().enumerate() {
            let first = 2 * u32::from(*pair);
            let at = RESOLVE_STRIDE * i as u64;
            encoder.resolve_query_set(&self.queries, first..first + 2, &self.resolve, at);
            encoder.copy_buffer_to_buffer(&self.resolve, at, &readback.buffer, 16 * i as u64, 16);
        }
        readback.pairs = std::mem::take(&mut self.written);
        let state = readback.state.clone();
        state.store(PENDING, Ordering::Release);
        encoder.map_buffer_on_submit(
            &readback.buffer,
            wgpu::MapMode::Read,
            ..,
            move |result| {
                state.store(
                    if result.is_ok() { MAPPED } else { FAILED },
                    Ordering::Release,
                );
            },
        );
    }
}



struct RenderTarget {
    color: wgpu::TextureView,
    coverage: Option<wgpu::TextureView>,
    group: wgpu::BindGroup,
}

#[derive(Clone, Copy, PartialEq)]
struct Dimensions {
    window: [u32; 2],
    scale: f32,
    downscale: bool,
    layered: bool,
    format: wgpu::TextureFormat,
}

struct FramebufferBlitter {
    normal: wgpu::RenderPipeline,
    fast: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl FramebufferBlitter {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, layered: bool) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Gnetum blit"),
            source: wgpu::ShaderSource::Wgsl(include_str!("gnetum_blit.wgsl").into()),
        });
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Gnetum blit"),
            entries: &[
                texture(0),
                texture(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Gnetum blit"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let over = |source| {
            let component = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: source,
                operation: wgpu::BlendOperation::Add,
            };
            wgpu::BlendState {
                color: component,
                alpha: component,
            }
        };
        let color = Some(wgpu::ColorTargetState {
            format,
            blend: Some(over(wgpu::BlendFactor::OneMinusSrcAlpha)),
            write_mask: wgpu::ColorWrites::ALL,
        });
        let coverage = Some(wgpu::ColorTargetState {
            format: hud_coverage::FORMAT,
            blend: Some(over(wgpu::BlendFactor::OneMinusSrc)),
            write_mask: wgpu::ColorWrites::RED,
        });
        let targets = [color, coverage];
        let pipeline = |entry_point| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Gnetum blit"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    compilation_options: Default::default(),
                    targets: &targets[..1 + usize::from(layered)],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let (normal, fast) = if layered {
            (pipeline("fs_layered"), pipeline("fs_layered_fast"))
        } else {
            (pipeline("fs_main"), pipeline("fs_fast"))
        };
        Self {
            normal,
            fast,
            layout,
        }
    }
}



struct Framebuffers {
    dimensions: Dimensions,
    size: [u32; 2],
    back: RenderTarget,
    front: RenderTarget,
    depth: Option<wgpu::TextureView>,
}

impl Framebuffers {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        blitter: &FramebufferBlitter,
        dimensions: Dimensions,
    ) -> Self {
        let format = dimensions.format;
        let size = if dimensions.downscale {
            dimensions
                .window
                .map(|side| (side as f32 / dimensions.scale).ceil().max(1.0) as u32)
        } else {
            dimensions.window
        };
        let texture = |label, format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let sampled =
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let ratio = if dimensions.downscale {
            dimensions.scale
        } else {
            1.0
        };
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Gnetum blit"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&[ratio, ratio, 0.0, 0.0]));
        let target = |label| {
            let color = texture(label, format, sampled);
            let coverage = dimensions
                .layered
                .then(|| texture("Gnetum coverage", hud_coverage::FORMAT, sampled));
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Gnetum blit"),
                layout: &blitter.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            coverage.as_ref().unwrap_or(&color),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            });
            RenderTarget {
                color,
                coverage,
                group,
            }
        };
        Self {
            dimensions,
            size,
            back: target("gnetum_back"),
            front: target("gnetum_front"),
            depth: dimensions.downscale.then(|| {
                texture(
                    "Gnetum depth",
                    wgpu::TextureFormat::Depth32Float,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                )
            }),
        }
    }

    fn swap_framebuffers(&mut self) {
        std::mem::swap(&mut self.back, &mut self.front);
    }

    fn clear(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut attachments = [
            Some(hud_coverage::attachment(&self.back.color)),
            self.back.coverage.as_ref().map(hud_coverage::attachment),
        ];
        for attachment in attachments.iter_mut().flatten() {
            attachment.ops.load = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        }
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Gnetum clear"),
            color_attachments: &attachments[..1 + usize::from(self.back.coverage.is_some())],
            ..Default::default()
        });
    }
}



pub(super) struct GnetumFrames {
    blitter: FramebufferBlitter,
    framebuffers: Framebuffers,
    timer: Option<GpuTimer>,
    blit_pending: bool,
    lost: bool,
    blit_cpu: i64,
}

impl Renderer {
    pub fn scaled_screenshot_pending(&self) -> bool {
        self.screenshot_size().is_some()
    }

    pub fn release_gnetum(&mut self) {
        self.gnetum = None;
        self.hud.end_back();
    }

    pub fn prepare_gnetum(
        &mut self,
        downscale: bool,
        scale: f32,
        samples: &mut GpuSamples,
    ) -> Option<bool> {
        let layered = self.hdr.as_ref().is_some_and(|hdr| hdr.layered());
        let format = if layered {
            hud_coverage::HUD_FORMAT
        } else {
            self.hud.target_format()
        };
        let dimensions = Dimensions {
            window: [self.config.width, self.config.height],
            scale,
            downscale,
            layered,
            format,
        };
        if dimensions.window.contains(&0) || self.device_lost() {
            return None;
        }
        if let Some(gnetum) = &mut self.gnetum {
            if let Some(timer) = &mut gnetum.timer {
                for (pair, nanos) in timer.elapsed.drain(..) {
                    samples.store(usize::from(pair), nanos);
                }
            }
            samples.blit_cpu = gnetum.blit_cpu;
            if gnetum.framebuffers.dimensions == dimensions {
                return Some(std::mem::take(&mut gnetum.lost));
            }
        }
        let old = self.gnetum.take();
        let (timer, blitter) = match old.map(|old| *old) {
            Some(old) => (
                old.timer,
                Some(old.blitter).filter(|_| old.framebuffers.dimensions.format == format),
            ),
            None => (GpuTimer::new(&self.device, &self.queue), None),
        };
        samples.supported = timer.is_some();
        self.hud.prepare_back(&self.device);
        let blitter =
            blitter.unwrap_or_else(|| FramebufferBlitter::new(&self.device, format, layered));
        let framebuffers =
            frame_targets::checked(&self.device, frame_targets::Kind::GnetumFramebuffers, || {
                Framebuffers::new(&self.device, &self.queue, &blitter, dimensions)
            })?;
        self.gnetum = Some(Box::new(GnetumFrames {
            blitter,
            framebuffers,
            timer,
            blit_pending: false,
            lost: false,
            blit_cpu: 0,
        }));
        Some(true)
    }



    pub(super) fn draw_gnetum_passes(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        hud: &crate::hud::HudBatch,
        layered: bool,
        real: bool,
        mut timing: Option<&mut pack_timing::PassTiming>,
    ) {
        let Some(plan) = &hud.gnetum else { return };
        let Some(gnetum) = &mut self.gnetum else {
            return;
        };
        gnetum.blit_pending = true;
        let dimensions = gnetum.framebuffers.dimensions;
        if plan.hud_slot.is_none()
            && (dimensions.window != [self.config.width, self.config.height]
                || dimensions.layered != layered)
        {
            gnetum.blit_pending = false;
            gnetum.lost = true;
            return;
        }
        if !real {
            return;
        }
        if let Some(timer) = &mut gnetum.timer {
            timer.read();
        }
        if plan.restart {
            gnetum.framebuffers.clear(encoder);
        }
        if let Some(timer) = &mut gnetum.timer {
            timer.write(encoder, plan.pass_slot, false);
        }
        let framebuffers = &mut gnetum.framebuffers;
        let ratio = if dimensions.downscale {
            dimensions.scale
        } else {
            1.0
        };
        self.hud
            .begin_back(dimensions.window.map(|side| side as f32 / ratio), ratio);
        let depth = framebuffers
            .depth
            .as_ref()
            .or(self.depth.as_ref())
            .expect(super::WINDOW_DEPTH);
        for range in plan.back() {
            self.hud.draw_range(
                encoder,
                &framebuffers.back.color,
                framebuffers.back.coverage.as_ref(),
                depth,
                hud,
                framebuffers.size,
                range,
                timing.as_deref_mut(),
            );
        }
        self.hud.end_back();
        if let Some(timer) = &mut gnetum.timer {
            timer.write(encoder, plan.pass_slot, true);
        }
        if let Some(finish) = plan.finish {
            if finish == Finish::Swap {
                framebuffers.swap_framebuffers();
            }
            framebuffers.clear(encoder);
        }
    }

    pub(super) fn draw_hud_parts(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        surfaces: &HudSurfaces<'_>,
        range: Range<u32>,
        real: bool,
        mut timing: Option<&mut pack_timing::PassTiming>,
    ) {
        let Some(plan) = &surfaces.hud.gnetum else {
            self.draw_hud_range(encoder, surfaces, range, timing);
            return;
        };
        let at = surfaces.hud.blur_at;
        let here = range.start <= at
            && at <= range.end
            && (self.gnetum.as_mut()).is_some_and(|g| std::mem::take(&mut g.blit_pending));
        let split = if here { at } else { range.end };
        let slot = plan.hud_slot.filter(|_| here && real);
        self.write_gnetum_timestamp(encoder, slot, false);
        for part in plan.direct(range.start..split) {
            self.draw_hud_range(encoder, surfaces, part, timing.as_deref_mut());
        }
        self.write_gnetum_timestamp(encoder, slot, true);
        if !here {
            return;
        }
        if plan.blit {
            let slot = plan.blit_slot.filter(|_| real);
            let began = Instant::now();
            self.write_gnetum_timestamp(encoder, slot, false);
            self.blit_gnetum(encoder, surfaces, plan.fast_fbo_blit, timing.as_deref_mut());
            self.write_gnetum_timestamp(encoder, slot, true);
            if let Some(gnetum) = &mut self.gnetum {
                gnetum.blit_cpu = began.elapsed().as_nanos() as i64;
            }
        }
        if let Some(timer) = self.gnetum.as_mut().and_then(|g| g.timer.as_mut()) {
            timer.resolve(encoder);
        }
        for part in plan.direct(split..range.end) {
            self.draw_hud_range(encoder, surfaces, part, timing.as_deref_mut());
        }
    }

    fn write_gnetum_timestamp(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        slot: Option<u8>,
        end: bool,
    ) {
        if let Some(timer) = self.gnetum.as_mut().and_then(|g| g.timer.as_mut()) {
            timer.write(encoder, slot, end);
        }
    }

    fn blit_gnetum(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        surfaces: &HudSurfaces<'_>,
        fast: bool,
        timing: Option<&mut pack_timing::PassTiming>,
    ) {
        let Some(gnetum) = &self.gnetum else { return };
        if gnetum.framebuffers.dimensions.layered != surfaces.coverage.is_some() {
            return;
        }
        let attachments = [
            Some(hud_coverage::attachment(surfaces.hud_target)),
            surfaces.coverage.map(hud_coverage::attachment),
        ];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Gnetum blit"),
            timestamp_writes: timing.and_then(|t| t.writes("HUD")),
            color_attachments: &attachments[..1 + usize::from(surfaces.coverage.is_some())],
            ..Default::default()
        });
        pass.set_pipeline(if fast {
            &gnetum.blitter.fast
        } else {
            &gnetum.blitter.normal
        });
        pass.set_bind_group(0, &gnetum.framebuffers.front.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
