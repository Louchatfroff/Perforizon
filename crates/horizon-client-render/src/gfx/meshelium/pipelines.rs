// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/vk/TerrainDrawPipeline.java
//   common/src/main/java/com/deds/meshelium/vk/TerrainOcclusion.java
//   common/src/main/java/com/deds/meshelium/vk/OcclusionHalfResTarget.java

use super::shaders;



pub const PUSH_BYTES: u32 = 32;
pub const OCC_PUSH_BYTES: u32 = 16;
pub const DOWN_PUSH_BYTES: u32 = 8;
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const FEATURES: wgpu::Features = wgpu::Features::EXPERIMENTAL_MESH_SHADER
    .union(wgpu::Features::IMMEDIATES)
    .union(wgpu::Features::SHADER_EARLY_DEPTH_TEST);



#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BoxDepth {
    Full,
    HalfFlat,
    HalfBias,
}



pub struct TerrainPipelines {
    pub layout: wgpu::BindGroupLayout,
    pub task_cull: wgpu::RenderPipeline,
    pub translucent: wgpu::RenderPipeline,
}



impl TerrainPipelines {
    pub fn new(
        device: &wgpu::Device,
        group0: &wgpu::BindGroupLayout,
        color_format: wgpu::TextureFormat,
        arena_blocks: u32,
        arena_block_shift: u32,
        constants: &[(&str, f64)],
    ) -> Self {
        let task = wgpu::ShaderStages::TASK;
        let mesh = wgpu::ShaderStages::MESH;
        let mut entries = vec![
            uniform(1, task | mesh),
            storage(7, task | mesh, true),
            storage(8, task, true),
            storage(9, task, true),
            storage(10, task | mesh, true),
            storage(11, task, false),
        ];
        entries.extend((0..arena_blocks).map(|b| storage(shaders::ARENA_BINDING + b, mesh, true)));
        let layout = bind_group_layout(device, "Meshelium terrain", &entries);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Meshelium terrain"),
            bind_group_layouts: &[Some(group0), Some(&layout)],
            immediate_size: PUSH_BYTES,
        });
        let build = |translucent: bool| {
            let source = shaders::terrain_shader(translucent, arena_blocks, arena_block_shift);
            let (mesh, fragment, blend) = if translucent {
                (
                    shaders::TRANSLUCENT_ENTRY,
                    shaders::TRANSLUCENT_FRAGMENT_ENTRY,
                    Some(wgpu::BlendState::ALPHA_BLENDING),
                )
            } else {
                (shaders::MESH_ENTRY, shaders::FRAGMENT_ENTRY, None)
            };
            MeshPipeline {
                layout: &pipeline_layout,
                module: &shader(device, "Meshelium terrain", source),
                task: (!translucent).then_some(shaders::TASK_ENTRY),
                mesh,
                fragment,
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                cull_mode: Some(wgpu::Face::Back),
                depth_write: true,
                depth_compare: wgpu::CompareFunction::GreaterEqual,
                bias: wgpu::DepthBiasState::default(),
                constants,
            }
            .create(device)
        };
        Self {
            task_cull: build(false),
            translucent: build(true),
            layout,
        }
    }
}



pub struct OcclusionPipelines {
    pub region_layout: wgpu::BindGroupLayout,
    pub section_layout: wgpu::BindGroupLayout,
    pub region_raster: wgpu::RenderPipeline,
    pub section_raster: wgpu::RenderPipeline,
}



impl OcclusionPipelines {
    pub fn new(device: &wgpu::Device, depth: BoxDepth) -> Self {
        let task = wgpu::ShaderStages::TASK;
        let mesh = wgpu::ShaderStages::MESH;
        let stamps = storage(3, mesh | wgpu::ShaderStages::FRAGMENT, false);
        let region_layout = bind_group_layout(
            device,
            "Meshelium region raster",
            &[storage(0, mesh, true), uniform(1, mesh), stamps],
        );
        let section_layout = bind_group_layout(
            device,
            "Meshelium section raster",
            &[
                storage(0, task, true),
                uniform(1, mesh),
                stamps,
                storage(4, task, true),
                storage(5, mesh, true),
            ],
        );
        let module = shader(
            device,
            "Meshelium occlusion",
            shaders::occlusion_shader(depth != BoxDepth::Full, depth == BoxDepth::HalfFlat),
        );
        let bias = match depth {
            BoxDepth::HalfBias => wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
            _ => wgpu::DepthBiasState::default(),
        };
        let build = |layout: &wgpu::BindGroupLayout, task, mesh| {
            MeshPipeline {
                layout: &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Meshelium occlusion"),
                    bind_group_layouts: &[Some(layout)],
                    immediate_size: OCC_PUSH_BYTES,
                }),
                module: &module,
                task,
                mesh,
                fragment: shaders::BOX_ENTRY,
                targets: &[],
                cull_mode: None,
                depth_write: false,
                depth_compare: wgpu::CompareFunction::GreaterEqual,
                bias,
                constants: &[],
            }
            .create(device)
        };
        Self {
            region_raster: build(&region_layout, None, shaders::REGION_RASTER_ENTRY),
            section_raster: build(
                &section_layout,
                Some(shaders::SECTION_RASTER_TASK_ENTRY),
                shaders::SECTION_RASTER_ENTRY,
            ),
            region_layout,
            section_layout,
        }
    }
}



pub struct DownsamplePipeline {
    pub layout: wgpu::BindGroupLayout,
    pub pipeline: wgpu::RenderPipeline,
}



impl DownsamplePipeline {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = bind_group_layout(
            device,
            "Meshelium depth downsample",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        );
        let pipeline = MeshPipeline {
            layout: &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Meshelium depth downsample"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: DOWN_PUSH_BYTES,
            }),
            module: &shader(
                device,
                "Meshelium depth downsample",
                shaders::DEPTH_DOWNSAMPLE_SHADER.to_owned(),
            ),
            task: None,
            mesh: shaders::DOWNSAMPLE_ENTRY,
            fragment: shaders::DOWNSAMPLE_FRAGMENT_ENTRY,
            targets: &[],
            cull_mode: None,
            depth_write: true,
            depth_compare: wgpu::CompareFunction::Always,
            bias: wgpu::DepthBiasState::default(),
            constants: &[],
        }
        .create(device);
        Self { layout, pipeline }
    }
}



struct MeshPipeline<'a> {
    layout: &'a wgpu::PipelineLayout,
    module: &'a wgpu::ShaderModule,
    task: Option<&'a str>,
    mesh: &'a str,
    fragment: &'a str,
    targets: &'a [Option<wgpu::ColorTargetState>],
    cull_mode: Option<wgpu::Face>,
    depth_write: bool,
    depth_compare: wgpu::CompareFunction,
    bias: wgpu::DepthBiasState,
    constants: &'a [(&'a str, f64)],
}



impl MeshPipeline<'_> {
    fn create(&self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let compilation_options = wgpu::PipelineCompilationOptions {
            constants: self.constants,
            zero_initialize_workgroup_memory: false,
        };
        device.create_mesh_pipeline(&wgpu::MeshPipelineDescriptor {
            label: Some(self.mesh),
            layout: Some(self.layout),
            task: self.task.map(|entry| wgpu::TaskState {
                module: self.module,
                entry_point: Some(entry),
                compilation_options: compilation_options.clone(),
            }),
            mesh: wgpu::MeshState {
                module: self.module,
                entry_point: Some(self.mesh),
                compilation_options: compilation_options.clone(),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: self.cull_mode,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(self.depth_write),
                depth_compare: Some(self.depth_compare),
                stencil: wgpu::StencilState::default(),
                bias: self.bias,
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: self.module,
                entry_point: Some(self.fragment),
                compilation_options,
                targets: self.targets,
            }),
            multiview: None,
            cache: None,
        })
    }
}



fn shader(device: &wgpu::Device, label: &str, source: String) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}



fn bind_group_layout(
    device: &wgpu::Device,
    label: &str,
    entries: &[wgpu::BindGroupLayoutEntry],
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries,
    })
}



fn uniform(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    buffer(binding, visibility, wgpu::BufferBindingType::Uniform)
}



fn storage(
    binding: u32,
    visibility: wgpu::ShaderStages,
    read_only: bool,
) -> wgpu::BindGroupLayoutEntry {
    buffer(
        binding,
        visibility,
        wgpu::BufferBindingType::Storage { read_only },
    )
}



fn buffer(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BufferBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
