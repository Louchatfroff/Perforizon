use std::time::{Duration, Instant};

use glam::{Mat3, Mat4, Vec2, Vec3};

use super::frame_targets::{self, Kind, frame_lost};
use super::{Frame, GpuChecks, Overlay, Renderer, gpu_wait};
use crate::camera::view_matrix;

const LARGEST_TURN: f64 = 10.0;
const WORLD_LIMIT: Duration = Duration::from_millis(50);

#[derive(Clone, Copy)]
pub struct LateLook {
    pub pending: fn() -> (f64, f64),
    pub motion_scale: f64,
    pub degrees: (f64, f64),
    pub measured: bool,
}

pub(super) struct WorldSubmitted(Option<wgpu::SubmissionIndex>);

struct Source {
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
}

pub(super) struct FrameWarp {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    matrix: wgpu::Buffer,
    format: wgpu::TextureFormat,
    source: Option<Source>,
    no_room: Option<wgpu::Extent3d>,
}



fn shown_motion((x, y): (f64, f64), (yaw, pitch): (f64, f64)) -> (f64, f64) {
    let turn = (x * yaw).hypot(y * pitch);
    let part = if turn > LARGEST_TURN {
        LARGEST_TURN / turn
    } else {
        1.0
    };
    (x * part, y * part)
}

fn source_from_shown(pose: Mat4, drawn: (f32, f32), shown: (f32, f32), tan: Vec2) -> Mat3 {
    let view = |(yaw, pitch)| Mat3::from_mat4(pose * view_matrix(yaw, pitch));
    let clip = Mat3::from_diagonal(Vec3::new(1.0 / tan.x, 1.0 / tan.y, -1.0));
    let matrix = clip * view(drawn) * view(shown).inverse() * clip.inverse();
    if matrix.is_finite() {
        matrix
    } else {
        Mat3::IDENTITY
    }
}

fn columns(matrix: Mat3) -> [[f32; 4]; 3] {
    [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(|axis| axis.extend(0.0).to_array())
}



impl FrameWarp {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Frame warp"),
            source: wgpu::ShaderSource::Wgsl(include_str!("frame_warp.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Frame warp"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Frame warp"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Frame warp"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            layout,
            pipeline,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Frame warp"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                ..Default::default()
            }),
            matrix: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Frame warp"),
                size: size_of::<[[f32; 4]; 3]>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            format,
            source: None,
            no_room: None,
        }
    }

    fn fit(&mut self, device: &wgpu::Device, target: &wgpu::Texture) -> bool {
        let (size, format) = (target.size(), target.format().remove_srgb_suffix());
        if self
            .source
            .as_ref()
            .is_some_and(|s| s.texture.size() == size && s.texture.format() == format)
        {
            return true;
        }
        if self.no_room == Some(size) {
            return false;
        }
        self.source = None;
        self.source = frame_targets::made(device, Kind::FrameWarp, || {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Frame warp"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&Default::default());
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Frame warp"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.matrix.as_entire_binding(),
                    },
                ],
            });
            Source { texture, group }
        });
        self.no_room = self.source.is_none().then_some(size);
        self.source.is_some()
    }

    fn keep(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture) {
        if let Some(source) = &self.source {
            encoder.copy_texture_to_texture(
                target.as_image_copy(),
                source.texture.as_image_copy(),
                target.size(),
            );
        }
    }

    fn draw(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let Some(source) = &self.source else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Frame warp"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &source.group, &[]);
        pass.draw(0..3, 0..1);
    }
}



impl Renderer {
    pub fn set_frame_warp(&mut self, on: bool) {
        if !on {
            self.frame_warp = None;
            self.late_look = None;
        }
    }

    pub fn set_late_look(&mut self, look: Option<LateLook>) {
        self.late_look = look;
    }

    pub fn take_shown_look(&mut self) -> Option<(f64, f64)> {
        self.shown_look.take()
    }

    pub(super) fn warps(&self, frame: &Frame) -> bool {
        self.late_look.is_some()
            && self.surface.is_some()
            && self.frame_export.is_none()
            && self.screenshot.is_none()
            && !self.frame_gen.on
            && !crate::render_slots::frame_generation::is_installed()
            && !frame.title
            && !frame.gui_only
            && frame.first_person
            && frame.menu_blur.is_none()
            && frame.world_warp.is_none()
    }

    pub(super) fn warp_ready(&mut self, target: &wgpu::Texture) -> bool {
        if !target.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            return false;
        }
        let format = self.output.frame.overlay_format;
        if self.frame_warp.as_ref().is_none_or(|w| w.format != format) {
            self.frame_warp = Some(FrameWarp::new(&self.device, format));
        }
        self.frame_warp
            .as_mut()
            .is_some_and(|w| w.fit(&self.device, target))
    }

    pub(super) fn outline_before_warp(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Frame,
        (target, view): (&wgpu::Texture, &wgpu::TextureView),
        overlay: &mut Overlay,
    ) {
        let mut timing = self.own_timing.take();
        let packed = overlay.pack_outline
            && self.pack_outline(encoder, frame, (target, view), overlay, timing.as_mut());
        self.entity_outline.draw(
            encoder,
            view,
            &self.entity_group,
            &self.indices,
            &self.entity_buffer,
            (self.post_effects.as_ref())
                .filter(|_| packed)
                .and_then(|post| Some((&self.device, post.outline()?))),
            timing.as_mut(),
        );
        self.own_timing = timing;
        overlay.outlined = true;
    }

    pub(super) fn submit_world(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        copies: &mut Option<wgpu::CommandBuffer>,
        backstop: Option<GpuChecks>,
        (target, view): (&wgpu::Texture, &wgpu::TextureView),
    ) -> Option<WorldSubmitted> {
        let lost = |checks: GpuChecks| {
            let (memory, validation) = checks.errors();
            frame_lost(memory, validation)
        };
        if let Some(warp) = &self.frame_warp {
            warp.keep(encoder, target);
        }
        let format = self.output.frame.overlay_format;
        if let Some(timer) = &mut self.gpu_timer {
            timer.end(&self.device, encoder, (view, format));
        }
        if backstop.is_some_and(lost) {
            return None;
        }
        self.uploads.finish(encoder);
        let finishing = GpuChecks::push(&self.device);
        let next = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Horizon overlay"),
            });
        let commands = std::mem::replace(encoder, next).finish();
        if lost(finishing) {
            return None;
        }
        let head = self.world_post.take_head();
        let world = self
            .queue
            .submit(copies.take().into_iter().chain(head).chain([commands]));
        if let Some(warp) = &self.frame_warp {
            warp.draw(encoder, view);
        }
        Some(WorldSubmitted(world))
    }

    pub(super) fn aim_warp(
        &mut self,
        WorldSubmitted(world): WorldSubmitted,
        frame: &Frame,
    ) -> Option<Instant> {
        let began = Instant::now();
        let _ = gpu_wait::wait(&self.device, world, Some(WORLD_LIMIT));
        self.last_wait += began.elapsed();
        let look = self.late_look.take()?;
        let warp = self.frame_warp.as_ref()?;
        let sampled = Instant::now();
        let (x, y) = (look.pending)();
        let motion = shown_motion((x * look.motion_scale, y * look.motion_scale), look.degrees);
        let shown = (
            frame.yaw + (motion.0 * look.degrees.0) as f32,
            (frame.pitch + (motion.1 * look.degrees.1) as f32).clamp(-90.0, 90.0),
        );
        let tan = (frame.fov_degrees.to_radians() / 2.0).tan();
        let aspect = self.config.width as f32 / self.config.height.max(1) as f32;
        let matrix = source_from_shown(
            frame.bob * frame.spin,
            (frame.yaw, frame.pitch),
            shown,
            Vec2::new(tan * aspect, tan),
        );
        self.queue
            .write_buffer(&warp.matrix, 0, bytemuck::cast_slice(&columns(matrix)));
        if motion == (0.0, 0.0) {
            return None;
        }
        self.shown_look = Some(motion);
        look.measured.then_some(sampled)
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    fn source(shown: (f32, f32), at: Vec2) -> Vec2 {
        let matrix = source_from_shown(Mat4::IDENTITY, (30.0, 10.0), shown, Vec2::new(1.6, 0.9));
        let source = matrix * at.extend(1.0);
        source.truncate() / source.z
    }

    #[test]
    fn a_still_mouse_leaves_the_picture_as_it_was() {
        for at in [Vec2::ZERO, Vec2::new(-1.0, 1.0), Vec2::new(0.4, -0.7)] {
            assert!((source((30.0, 10.0), at) - at).length() < 1e-4);
        }
    }

    #[test]
    fn a_turn_shows_what_was_on_that_side_of_the_centre() {
        let right = source_from_shown(Mat4::IDENTITY, (0.0, 0.0), (5.0, 0.0), Vec2::new(1.6, 0.9));
        let centre = right * Vec3::Z;
        assert!((centre.x / centre.z - 5.0_f32.to_radians().tan() / 1.6).abs() < 1e-4);
        assert!((centre.y / centre.z).abs() < 1e-4);

        let down = source_from_shown(Mat4::IDENTITY, (0.0, 0.0), (0.0, 5.0), Vec2::new(1.6, 0.9));
        let centre = down * Vec3::Z;
        assert!((centre.y / centre.z + 5.0_f32.to_radians().tan() / 0.9).abs() < 1e-4);
    }

    #[test]
    fn a_large_turn_is_shown_in_part() {
        assert_eq!(shown_motion((3.0, 4.0), (1.0, 1.0)), (3.0, 4.0));
        let (x, y) = shown_motion((300.0, -400.0), (0.1, 0.1));
        assert!((x - 60.0).abs() < 1e-9 && (y + 80.0).abs() < 1e-9);
    }
}
