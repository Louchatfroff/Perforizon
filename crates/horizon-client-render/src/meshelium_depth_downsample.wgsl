// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/resources/assets/meshelium/shaders/occlusion/depth_downsample.mesh
//   common/src/main/resources/assets/meshelium/shaders/occlusion/depth_downsample.frag

enable wgpu_mesh_shader;



@group(0) @binding(0) var main_depth: texture_depth_2d;
var<immediate> src_size: vec2<i32>;



struct DownVertex {
    @builtin(position) clip: vec4<f32>,
}



struct DownPrimitive {
    @builtin(triangle_indices) indices: vec3<u32>,
}



struct DownMeshOutput {
    @builtin(vertex_count) vertex_count: u32,
    @builtin(primitive_count) primitive_count: u32,
    @builtin(vertices) vertices: array<DownVertex, 3>,
    @builtin(primitives) primitives: array<DownPrimitive, 1>,
}
var<workgroup> down_out: DownMeshOutput;



@mesh(down_out) @workgroup_size(1)
fn ms_depth_downsample() {
    down_out.vertex_count = 3u;
    down_out.primitive_count = 1u;
    down_out.vertices[0].clip = vec4<f32>(-1.0, -1.0, 0.5, 1.0);
    down_out.vertices[1].clip = vec4<f32>(3.0, -1.0, 0.5, 1.0);
    down_out.vertices[2].clip = vec4<f32>(-1.0, 3.0, 0.5, 1.0);
    down_out.primitives[0].indices = vec3<u32>(0u, 1u, 2u);
}



@fragment
fn fs_depth_downsample(@builtin(position) frag_coord: vec4<f32>) -> @builtin(frag_depth) f32 {
    let p = vec2<i32>(frag_coord.xy);
    let odd = src_size & vec2<i32>(1);
    let base = 2 * p - odd;
    let n = vec2<i32>(2) + odd;
    let hi = src_size - vec2<i32>(1);
    var z = 1.0;
    for (var y = 0; y < n.y; y++) {
        for (var x = 0; x < n.x; x++) {
            let c = clamp(base + vec2<i32>(x, y), vec2<i32>(0), hi);
            z = min(z, textureLoad(main_depth, c, 0));
        }
    }
    return z;
}
