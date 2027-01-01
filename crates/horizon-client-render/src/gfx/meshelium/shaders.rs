// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/resources/assets/meshelium/shaders/terrain.mesh
//   common/src/main/java/com/deds/meshelium/vk/TerrainDrawPipeline.java
//   common/src/main/java/com/deds/meshelium/vk/TerrainDrawer.java

use super::vertex_codec::TILED_PAIR;



pub const WORKGROUP_QUADS: u32 = 32;
pub const TASK_WG_SECTIONS: u32 = 32;
pub const TRANS_QUADS: u32 = 32;
pub const ARENA_BINDING: u32 = 16;



pub const TASK_ENTRY: &str = "ts_meshelium_terrain";
pub const MESH_ENTRY: &str = "ms_meshelium_terrain";
pub const DIRECT_ENTRY: &str = "ms_meshelium_direct";
pub const TRANSLUCENT_ENTRY: &str = "ms_meshelium_translucent";
pub const FRAGMENT_ENTRY: &str = "fs_meshelium_terrain";
pub const TRANSLUCENT_FRAGMENT_ENTRY: &str = "fs_meshelium_translucent";
pub const REGION_RASTER_ENTRY: &str = "ms_region_raster";
pub const SECTION_RASTER_TASK_ENTRY: &str = "ts_section_raster";
pub const SECTION_RASTER_ENTRY: &str = "ms_section_raster";
pub const BOX_ENTRY: &str = "fs_box";
pub const DOWNSAMPLE_ENTRY: &str = "ms_depth_downsample";
pub const DOWNSAMPLE_FRAGMENT_ENTRY: &str = "fs_depth_downsample";
pub const DEPTH_DOWNSAMPLE_SHADER: &str = include_str!("../../meshelium_depth_downsample.wgsl");



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkgroupQuads {
    pub mesh: u32,
    pub translucent: u32,
}



impl WorkgroupQuads {
    pub fn for_limits(limits: &wgpu::Limits) -> Self {
        let output = (limits.max_mesh_output_vertices / 4)
            .min(limits.max_mesh_output_primitives / 2)
            .max(1);
        let invocations = limits
            .max_mesh_invocations_per_workgroup
            .min(limits.max_mesh_invocations_per_dimension)
            .max(1);
        Self {
            mesh: WORKGROUP_QUADS.min(output).min(invocations),
            translucent: TRANS_QUADS.min(output),
        }
    }
}



pub fn terrain_shader(
    translucent: bool,
    arena_blocks: u32,
    arena_block_shift: u32,
    quads: WorkgroupQuads,
) -> String {
    let max_quads = if translucent {
        quads.translucent
    } else {
        quads.mesh
    };
    let (workgroup_quads, trans_quads) = (quads.mesh, quads.translucent);
    [
        "enable wgpu_mesh_shader;\n",
        &crate::gfx::terrain_shader(),
        &format!(
            "const MESHELIUM_WG_SIZE: u32 = {workgroup_quads}u;\n\
             const MESHELIUM_TASK_WG_SIZE: u32 = {TASK_WG_SECTIONS}u;\n\
             const MESHELIUM_TRANS_QUADS: u32 = {trans_quads}u;\n\
             const MESHELIUM_TILED_PAIR: u32 = {TILED_PAIR}u;\n\
             const MESHELIUM_MAX_VERTICES: u32 = {}u;\n\
             const MESHELIUM_MAX_PRIMITIVES: u32 = {}u;\n",
            max_quads * 4,
            max_quads * 2,
        ),
        &arena_fetch(arena_blocks, arena_block_shift),
        include_str!("../../meshelium_terrain.wgsl"),
    ]
    .concat()
}



fn arena_fetch(blocks: u32, block_shift: u32) -> String {
    let bindings: String = (0..blocks)
        .map(|b| {
            format!(
                "@group(1) @binding({}) var<storage, read> terrain_block_{b}: array<vec4<u32>>;\n",
                ARENA_BINDING + b
            )
        })
        .collect();
    let cases: String = (0..blocks)
        .map(|b| format!("        case {b}u: {{ return terrain_block_{b}[idx]; }}\n"))
        .collect();
    format!(
        "{bindings}\
         fn meshelium_fetch_vertex(quad: u32, i: u32) -> vec4<u32> {{\n\
         \x20   let idx = ((quad & {}u) << 2u) + i;\n\
         \x20   switch quad >> {block_shift}u {{\n\
         {cases}\
         \x20       default: {{ return vec4<u32>(0u); }}\n\
         \x20   }}\n\
         }}\n",
        (1u32 << block_shift) - 1
    )
}



pub fn occlusion_shader(half_res: bool) -> String {
    include_str!("../../meshelium_occlusion.wgsl").replacen(
        "enable wgpu_mesh_shader;",
        &format!(
            "enable wgpu_mesh_shader;\nconst MESHELIUM_OCC_HALFRES: bool = {half_res};"
        ),
        1,
    )
}



#[cfg(test)]
mod tests {
    use super::*;
    use naga::ShaderStage;
    use naga::back::spv;



    const SET_MESH_OUTPUTS: u32 = 5295;
    const CONTROL_BARRIER: u32 = 224;



    fn barriers(entry: &str) -> usize {
        usize::from(entry == TRANSLUCENT_ENTRY)
    }



    fn spirv_ops(words: &[u32], op: u32) -> usize {
        let mut at = 5;
        let mut found = 0;
        while at < words.len() {
            found += usize::from(words[at] & 0xffff == op);
            at += (words[at] >> 16) as usize;
        }
        found
    }



    fn validate(label: &str, source: &str, entries: &[(ShaderStage, &str)]) {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{label} parse failed:\n{}", e.emit_to_string(source)));
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{label} validation failed:\n{}", e.emit_to_string(source)));
        let options = spv::Options {
            lang_version: (1, 4),
            capabilities: None,
            zero_initialize_workgroup_memory: spv::ZeroInitializeWorkgroupMemoryMode::None,
            ..Default::default()
        };
        for &(stage, name) in entries {
            let (module, info) = naga::back::pipeline_constants::process_overrides(
                &module,
                &info,
                Some((stage, name)),
                &Default::default(),
            )
            .unwrap_or_else(|e| panic!("{label} {name} overrides failed: {e}"));
            let pipeline = spv::PipelineOptions {
                shader_stage: stage,
                entry_point: name.to_owned(),
            };
            let words = spv::write_vec(&module, &info, &options, Some(&pipeline))
                .unwrap_or_else(|e| panic!("{label} {name} SPIR-V failed: {e}"));
            assert!(words.len() > 100);
            if stage == ShaderStage::Mesh {
                let calls = spirv_ops(&words, SET_MESH_OUTPUTS);
                assert_eq!(calls, 1, "{label} {name}");
                assert_eq!(
                    spirv_ops(&words, CONTROL_BARRIER),
                    barriers(name),
                    "{label} {name} stages its outputs"
                );
            }
        }
    }



    #[test]
    fn workgroups_fit_the_mesh_output_limits() {
        let limits = |vertices, primitives, invocations| {
            WorkgroupQuads::for_limits(&wgpu::Limits {
                max_mesh_output_vertices: vertices,
                max_mesh_output_primitives: primitives,
                max_mesh_invocations_per_workgroup: invocations,
                max_mesh_invocations_per_dimension: invocations,
                ..Default::default()
            })
        };
        let quads = |mesh, translucent| WorkgroupQuads { mesh, translucent };
        assert_eq!(limits(256, 256, 128), quads(32, 32));
        assert_eq!(limits(256, 128, 128), quads(32, 32));
        assert_eq!(limits(64, 256, 128), quads(16, 16));
        assert_eq!(limits(256, 256, 8), quads(8, 32));
        assert_eq!(limits(0, 0, 0), quads(1, 1));
    }



    #[test]
    fn terrain_modules_validate_and_write_spirv() {
        let full = WorkgroupQuads {
            mesh: WORKGROUP_QUADS,
            translucent: TRANS_QUADS,
        };
        let small = WorkgroupQuads {
            mesh: 16,
            translucent: 16,
        };
        for (blocks, shift, quads) in [(1, 22, full), (3, 23, small), (16, 23, full)] {
            validate(
                "opaque terrain",
                &terrain_shader(false, blocks, shift, quads),
                &[
                    (ShaderStage::Task, TASK_ENTRY),
                    (ShaderStage::Mesh, MESH_ENTRY),
                    (ShaderStage::Mesh, DIRECT_ENTRY),
                    (ShaderStage::Fragment, FRAGMENT_ENTRY),
                ],
            );
            validate(
                "translucent terrain",
                &terrain_shader(true, blocks, shift, quads),
                &[
                    (ShaderStage::Mesh, TRANSLUCENT_ENTRY),
                    (ShaderStage::Fragment, TRANSLUCENT_FRAGMENT_ENTRY),
                ],
            );
        }
    }



    #[test]
    fn occlusion_modules_validate_and_write_spirv() {
        for half_res in [false, true] {
            validate(
                "occlusion",
                &occlusion_shader(half_res),
                &[
                    (ShaderStage::Mesh, REGION_RASTER_ENTRY),
                    (ShaderStage::Task, SECTION_RASTER_TASK_ENTRY),
                    (ShaderStage::Mesh, SECTION_RASTER_ENTRY),
                    (ShaderStage::Fragment, BOX_ENTRY),
                ],
            );
        }
        validate(
            "depth downsample",
            DEPTH_DOWNSAMPLE_SHADER,
            &[
                (ShaderStage::Mesh, DOWNSAMPLE_ENTRY),
                (ShaderStage::Fragment, DOWNSAMPLE_FRAGMENT_ENTRY),
            ],
        );
    }
}
