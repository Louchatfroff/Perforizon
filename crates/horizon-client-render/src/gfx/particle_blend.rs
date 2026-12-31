// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) Polyfrost
// https://github.com/Polyfrost/OverflowParticles
// Commit 6a60cf1537368d935967e954e0a7488e74e3903f
// Sources: client/utils/ParticleBlend.kt, client/utils/BlendShader.kt, client/BlendedParticles.kt,
// client/BlendingRenderState.kt, mixin/client/Mixin_BlendParticles.java,
// mixin/client/Mixin_BlendedParticleOrder.java, mixin/client/Mixin_ImprovedTransparency.java

use super::{BLENDED_PARTICLE_OVERLAY, Vertex, linear_blend, oit};
use std::ops::Range;
use wgpu::{BlendComponent, BlendFactor as F, BlendOperation as Op};

const MODES: usize = 6;

const fn part(src_factor: F, dst_factor: F, operation: Op) -> BlendComponent {
    BlendComponent {
        src_factor,
        dst_factor,
        operation,
    }
}
const KEEP: BlendComponent = part(F::Zero, F::One, Op::Add);

struct Mode {
    label: &'static str,
    color: BlendComponent,
    alpha: BlendComponent,
    neutral: f64,
    light: bool,
}
const TABLE: [Mode; MODES] = [
    Mode {
        label: "Multiplied particles",
        color: part(F::Zero, F::Src, Op::Add),
        alpha: KEEP,
        neutral: 1.0,
        light: false,
    },
    Mode {
        label: "Screened particles",
        color: part(F::One, F::OneMinusSrc, Op::Add),
        alpha: part(F::One, F::OneMinusSrcAlpha, Op::Add),
        neutral: 0.0,
        light: false,
    },
    Mode {
        label: "Inverted particles",
        color: part(F::OneMinusDst, F::OneMinusSrc, Op::Add),
        alpha: KEEP,
        neutral: 0.0,
        light: false,
    },
    Mode {
        label: "Subtracted particles",
        color: part(F::SrcAlpha, F::One, Op::ReverseSubtract),
        alpha: KEEP,
        neutral: -1.0,
        light: true,
    },
    Mode {
        label: "Darkened particles",
        color: part(F::One, F::One, Op::Min),
        alpha: KEEP,
        neutral: 1.0,
        light: true,
    },
    Mode {
        label: "Lightened particles",
        color: part(F::One, F::One, Op::Max),
        alpha: KEEP,
        neutral: 0.0,
        light: true,
    },
];



#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    All,
    Behind,
    InFront,
}

pub(super) fn mode(layer: u32) -> Option<usize> {
    let mode = (layer & 0xffff).wrapping_sub(BLENDED_PARTICLE_OVERLAY) as usize;
    (mode < MODES).then_some(mode)
}

pub(super) fn blended_runs(
    additive: &[Vertex],
) -> impl Iterator<Item = (Range<u32>, usize)> + '_ {
    let mut first = 0u32;
    additive
        .as_chunks::<4>()
        .0
        .chunk_by(|a, b| mode(a[0].layer) == mode(b[0].layer))
        .filter_map(move |run| {
            let start = first;
            first += run.len() as u32;
            mode(run[0][0].layer).map(|mode| (start..first, mode))
        })
}

pub(super) fn has_blended(additive: &[Vertex]) -> bool {
    additive
        .as_chunks::<4>()
        .0
        .iter()
        .any(|quad| mode(quad[0].layer).is_some())
}

pub(super) fn plain_runs(
    additive: &[Vertex],
    quads: u32,
) -> impl Iterator<Item = Range<u32>> + '_ {
    let mut next = 0u32;
    blended_runs(additive)
        .map(|(run, _)| run)
        .chain(std::iter::once(quads..quads))
        .filter_map(move |run| {
            let plain = next..run.start;
            next = run.end;
            (!plain.is_empty()).then_some(plain)
        })
}



pub(super) struct ParticleBlends {
    frame: (wgpu::TextureFormat, bool),
    all: [wgpu::RenderPipeline; MODES],
    sides: Option<[[wgpu::RenderPipeline; MODES]; 2]>,
}
impl ParticleBlends {
    pub(super) fn ensure(
        slot: &mut Option<Self>,
        device: &wgpu::Device,
        entity: &wgpu::BindGroupLayout,
        frame: (wgpu::TextureFormat, bool),
        improved: bool,
    ) {
        if slot
            .as_ref()
            .is_some_and(|b| b.frame == frame && (b.sides.is_some() || !improved))
        {
            return;
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Horizon blended particles"),
            source: wgpu::ShaderSource::Wgsl(
                (super::entity_shader() + include_str!("particle_blend.wgsl")).into(),
            ),
        });
        let bounds = &oit::stage_layouts(device)[1];
        let set = |side: Side| {
            std::array::from_fn(|i| pipeline(device, &module, entity, bounds, frame, side, i))
        };
        *slot = Some(Self {
            frame,
            all: set(Side::All),
            sides: improved.then(|| [set(Side::Behind), set(Side::InFront)]),
        });
    }

    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        additive: &[Vertex],
        world_quads: u32,
        side: Side,
    ) {
        let pipelines = match (side, &self.sides) {
            (Side::Behind, Some([behind, _])) => behind,
            (Side::InFront, Some([_, in_front])) => in_front,
            _ => &self.all,
        };
        for (run, mode) in blended_runs(additive) {
            pass.set_pipeline(&pipelines[mode]);
            pass.draw_indexed(run.start * 6..run.end * 6, (world_quads * 4) as i32, 0..1);
        }
    }
}

fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entity: &wgpu::BindGroupLayout,
    bounds: &wgpu::BindGroupLayout,
    (format, linear): (wgpu::TextureFormat, bool),
    side: Side,
    mode: usize,
) -> wgpu::RenderPipeline {
    let mode = &TABLE[mode];
    let groups: &[Option<&wgpu::BindGroupLayout>] = match side {
        Side::All => &[Some(entity)],
        _ => &[Some(entity), None, Some(bounds)],
    };
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(mode.label),
        bind_group_layouts: groups,
        ..Default::default()
    });
    let [write_light, frame_linear] = linear_blend::frame_constants(format, linear);
    let mut constants = vec![
        write_light,
        frame_linear,
        ("PARTICLE_NEUTRAL", mode.neutral),
        ("PARTICLE_IS_LIGHT", f64::from(u8::from(mode.light))),
    ];
    if side != Side::All {
        constants.push((
            "PARTICLE_BEHIND",
            f64::from(u8::from(side == Side::Behind)),
        ));
    }
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(mode.label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_entity"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &super::ENTITY_ATTRIBUTES,
            })],
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
            stencil: Default::default(),
            bias: super::ENTITY_BIAS,
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(match side {
                Side::All => "fs_particle_blend",
                _ => "fs_particle_blend_side",
            }),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &constants,
                ..Default::default()
            },
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState {
                    color: mode.color,
                    alpha: mode.alpha,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}



impl super::Renderer {
    pub(super) fn draw_blended_side(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        oit: &oit::Oit,
        additive: &[Vertex],
        world_quads: u32,
        side: Side,
    ) {
        let Some(blends) = &self.particle_blends else {
            return;
        };
        if !has_blended(additive) || !oit.bind_bounds(pass) {
            return;
        }
        pass.set_bind_group(0, &self.entity_group, &[]);
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.set_vertex_buffer(0, self.entity_buffer.slice(..));
        blends.draw(pass, additive, world_quads, side);
        pass.set_bind_group(0, &self.group, &[]);
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_part_the_blended_quads_from_the_plain_ones() {
        let quad = |layer: u32| {
            [Vertex {
                layer,
                ..bytemuck::Zeroable::zeroed()
            }; 4]
        };
        let (add, multiply, lighten) = (45, BLENDED_PARTICLE_OVERLAY, BLENDED_PARTICLE_OVERLAY + 5);
        let list = [quad(add), quad(multiply), quad(multiply), quad(lighten), quad(3)].concat();
        let blended: Vec<_> = blended_runs(&list).collect();
        assert_eq!(blended, [(1..3, 0), (3..4, 5)]);
        let plain: Vec<_> = plain_runs(&list, 5).collect();
        assert_eq!(plain, [0..1, 4..5]);
    }
}
