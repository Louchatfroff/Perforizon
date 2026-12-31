// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce and the Gnetum contributors
// Translated from https://github.com/decce6/Gnetum
// commit 193b2c07c1760241a13e0a003ac9393e97d8beea:
// src/main/java/me/decce/gnetum/mixins/GuiRenderStateMixin.java
use super::{GUI_ADD, HudRenderer, HudVertex};



pub(super) struct Back {
    glint: wgpu::RenderPipeline,
    viewport: Option<[f32; 2]>,
}

impl HudRenderer {
    pub(crate) fn target_format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub(crate) fn prepare_back(&mut self, device: &wgpu::Device) {
        if self.back.is_some() {
            return;
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Gnetum model glint"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../hud.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Gnetum model glint"),
            bind_group_layouts: &[Some(&self.layout)],
            ..Default::default()
        });
        let attributes = wgpu::vertex_attr_array![0=>Float32x2,1=>Float32x2,2=>Unorm8x4,3=>Float32,4=>Float32x2,5=>Uint32];
        let glint = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Gnetum model glint"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<HudVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: self.format,
                    blend: Some(wgpu::BlendState {
                        color: GUI_ADD,
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Zero,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.back = Some(Back {
            glint,
            viewport: None,
        });
    }

    pub(crate) fn begin_back(&mut self, viewport: [f32; 2], ratio: f32) {
        if let Some(back) = &mut self.back {
            back.viewport = Some(viewport);
        }
        self.zoom = 1.0 / ratio;
    }

    pub(crate) fn end_back(&mut self) {
        if let Some(back) = &mut self.back {
            back.viewport = None;
        }
        self.zoom = 1.0;
    }

    pub(super) fn back_viewport(&self) -> Option<[f32; 2]> {
        self.back.as_ref()?.viewport
    }

    pub(super) fn back_glint(&self, coverage: bool) -> Option<&wgpu::RenderPipeline> {
        self.back
            .as_ref()
            .filter(|back| back.viewport.is_some() && !coverage)
            .map(|back| &back.glint)
    }
}
