use horizon_theme::style::{FROSTED, LIQUID};

use super::frame_targets::{self, Kind};
use super::hud_coverage::Pipeline;
use super::pack_timing::PassTiming;
use super::{HudSurfaces, Renderer};
use crate::hud::HudVertex;
use crate::menu_blur::MenuBlur;



const SHADER: &str = include_str!("glass.wgsl");
const CEILING: f32 = 0.45;
const FLAT_ALPHA: f32 = 0.94;
const MOST_BLUR: f32 = 48.;



#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    frame: [f32; 4],
    rim: [f32; 4],
    lens: [f32; 4],
    shadow: [f32; 4],
}

pub(crate) struct Glass {
    pipeline: Pipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    blur: MenuBlur,
    format: wgpu::TextureFormat,
    soft: Option<wgpu::TextureView>,
    soft_size: [u32; 2],
    blank: wgpu::TextureView,
    group: Option<wgpu::BindGroup>,
}

impl Glass {
    pub(crate) fn new(
        device: &wgpu::Device,
        overlay: wgpu::TextureFormat,
        hud: wgpu::TextureFormat,
        coverage: bool,
    ) -> Self {
        let source = || wgpu::ShaderSource::Wgsl(SHADER.into());
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Glass"),
            source: source(),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Glass bindings"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
            label: Some("Glass"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });



        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2,
            1 => Float32x2,
            2 => Unorm8x4,
            3 => Float32,
            4 => Float32x2,
            5 => Unorm8x4
        ];
        let desc = wgpu::RenderPipelineDescriptor {
            label: Some("Glass"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_glass"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<HudVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_glass"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: hud,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        };
        let pipeline =
            Pipeline::new(device, &desc, source(), coverage).expect("the glass's coverage");



        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Glass"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Glass"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let format = overlay.remove_srgb_suffix();
        let blank = target(device, format, [1, 1]);
        Self {
            pipeline,
            layout,
            sampler,
            uniform,
            blur: MenuBlur::new(device, format, true),
            format,
            soft: None,
            soft_size: [0, 0],
            blank,
            group: None,
        }
    }

    pub(super) fn taken(&self) -> bool {
        self.group.is_some()
    }

    pub(super) fn begin(&mut self) {
        self.group = None;
    }

    pub(super) fn release(&mut self) {
        self.group = None;
        self.soft = None;
        self.soft_size = [0, 0];
        self.blur.release();
    }



    fn ready(&mut self, device: &wgpu::Device, size: [u32; 2]) -> bool {
        if !self.blur.ready(device, size) {
            return false;
        }
        if self.soft_size != size {
            self.soft_size = size;
            self.soft = frame_targets::made(device, Kind::MenuBlur, || {
                target(device, self.format, size.map(|s| s.div_ceil(2)))
            });
        }
        self.soft.is_some()
    }

    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        pixels_per_gui: f32,
        strength: f32,
        seen: bool,
    ) {
        let pane = if strength > 0. { &LIQUID } else { &FROSTED };
        let uniform = Uniform {
            frame: [
                size[0] as f32,
                size[1] as f32,
                pixels_per_gui,
                f32::from(u8::from(!seen)),
            ],
            rim: [pane.rim_width / 2., pane.rim, pane.specular, pane.grain],
            lens: [
                pane.refraction / 2.,
                pane.refraction_edge / 2.,
                CEILING / (1. - CEILING),
                0.,
            ],
            shadow: [
                pane.shadow_blur / 2.,
                pane.shadow_y / 2.,
                pane.shadow,
                FLAT_ALPHA,
            ],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let view = self.soft.as_ref().filter(|_| seen).unwrap_or(&self.blank);
        self.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Glass"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        }));
    }

    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        range: std::ops::Range<u32>,
        coverage: bool,
    ) {
        if let Some(group) = &self.group {
            pass.set_pipeline(self.pipeline.get(coverage));
            pass.set_bind_group(0, group, &[]);
            pass.draw(range, 0..1);
        }
    }
}

fn target(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    size: [u32; 2],
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Glass backdrop"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}



impl Renderer {
    pub(super) fn take_glass_backdrop(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        surfaces: &HudSurfaces<'_>,
        strength: f32,
        mut timing: Option<&mut PassTiming>,
    ) {
        let size = [self.config.width, self.config.height];
        let scale = surfaces.hud.scale * self.hud.zoom;
        let overlay = self.output.frame.overlay_format;
        let device = &self.device;
        let glass = self.hud.glass(device, overlay);
        let layered = self.hdr.as_ref().filter(|_| surfaces.layered);
        let copies = self.config.usage.contains(wgpu::TextureUsages::COPY_SRC);
        let seen = (layered.is_some() || copies) && glass.ready(device, size);
        if seen {
            let (texture, view) = glass.blur.source(device, size);
            match layered {
                Some(hdr) => hdr.composite(encoder, &view, timing.as_deref_mut()),
                None => encoder.copy_texture_to_texture(
                    surfaces.target_texture.as_image_copy(),
                    texture.as_image_copy(),
                    wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                ),
            }
            let pane = if strength > 0. { &LIQUID } else { &FROSTED };
            let radius = (pane.blur / 2. * scale).min(MOST_BLUR);
            if let Some(soft) = &glass.soft {
                glass
                    .blur
                    .blur(device, &self.queue, encoder, soft, size, radius, timing);
            }
        }
        glass.prepare(device, &self.queue, size, scale, strength, seen);
    }
}



#[cfg(test)]
mod tests {
    #[test]
    fn the_glass_shader_validates() {
        let module = naga::front::wgsl::parse_str(super::SHADER).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
