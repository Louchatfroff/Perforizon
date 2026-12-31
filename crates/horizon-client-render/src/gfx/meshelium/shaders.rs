// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/resources/assets/meshelium/shaders/terrain.mesh
//   common/src/main/java/com/deds/meshelium/vk/TerrainDrawPipeline.java
//   common/src/main/java/com/deds/meshelium/vk/TerrainOcclusion.java

pub const WORKGROUP_QUADS: u32 = 32;
pub const TASK_WG_SECTIONS: u32 = 32;
pub const TRANS_QUADS: u32 = 64;
pub const ARENA_BINDING: u32 = 16;



pub const TASK_ENTRY: &str = "ts_meshelium_terrain";
pub const MESH_ENTRY: &str = "ms_meshelium_terrain";
pub const DIRECT_ENTRY: &str = "ms_meshelium_direct";
pub const TRANSLUCENT_ENTRY: &str = "ms_meshelium_translucent";
pub const FRAGMENT_ENTRY: &str = "fs_meshelium_terrain";
pub const NO_DISCARD_ENTRY: &str = "fs_meshelium_no_discard";
pub const TRANSLUCENT_FRAGMENT_ENTRY: &str = "fs_meshelium_translucent";
pub const REGION_RASTER_ENTRY: &str = "ms_region_raster";
pub const SECTION_RASTER_TASK_ENTRY: &str = "ts_section_raster";
pub const SECTION_RASTER_ENTRY: &str = "ms_section_raster";
pub const BOX_ENTRY: &str = "fs_box";
pub const DOWNSAMPLE_ENTRY: &str = "ms_depth_downsample";
pub const DOWNSAMPLE_FRAGMENT_ENTRY: &str = "fs_depth_downsample";
pub const DEPTH_DOWNSAMPLE_SHADER: &str = include_str!("../../meshelium_depth_downsample.wgsl");



pub fn terrain_shader(translucent: bool, arena_blocks: u32, arena_block_shift: u32) -> String {
    let max_quads = if translucent {
        TRANS_QUADS
    } else {
        WORKGROUP_QUADS
    };
    [
        "enable wgpu_mesh_shader;\n",
        &crate::gfx::terrain_shader(),
        &format!(
            "const MESHELIUM_WG_SIZE: u32 = {WORKGROUP_QUADS}u;\n\
             const MESHELIUM_TASK_WG_SIZE: u32 = {TASK_WG_SECTIONS}u;\n\
             const MESHELIUM_TRANS_QUADS: u32 = {TRANS_QUADS}u;\n\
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



pub fn occlusion_shader(half_res: bool, flat: bool) -> String {
    include_str!("../../meshelium_occlusion.wgsl").replacen(
        "enable wgpu_mesh_shader;",
        &format!(
            "enable wgpu_mesh_shader;\n\
             const MESHELIUM_OCC_HALFRES: bool = {half_res};\n\
             const MESHELIUM_OCC_HALFRES_FLAT: bool = {flat};"
        ),
        1,
    )
}



#[cfg(test)]
mod tests {
    use super::*;
    use naga::ShaderStage;
    use naga::back::spv;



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
        }
    }



    #[test]
    fn terrain_modules_validate_and_write_spirv() {
        for (blocks, shift) in [(1, 22), (3, 23), (16, 23)] {
            validate(
                "opaque terrain",
                &terrain_shader(false, blocks, shift),
                &[
                    (ShaderStage::Task, TASK_ENTRY),
                    (ShaderStage::Mesh, MESH_ENTRY),
                    (ShaderStage::Mesh, DIRECT_ENTRY),
                    (ShaderStage::Fragment, FRAGMENT_ENTRY),
                    (ShaderStage::Fragment, NO_DISCARD_ENTRY),
                ],
            );
            validate(
                "translucent terrain",
                &terrain_shader(true, blocks, shift),
                &[
                    (ShaderStage::Mesh, TRANSLUCENT_ENTRY),
                    (ShaderStage::Fragment, TRANSLUCENT_FRAGMENT_ENTRY),
                ],
            );
        }
    }



    #[test]
    fn occlusion_modules_validate_and_write_spirv() {
        for (half_res, flat) in [(false, false), (true, false), (true, true)] {
            validate(
                "occlusion",
                &occlusion_shader(half_res, flat),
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
