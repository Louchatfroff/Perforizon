// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/resources/assets/meshelium/shaders/occlusion/region_raster.mesh
//   common/src/main/resources/assets/meshelium/shaders/occlusion/section_raster.task
//   common/src/main/resources/assets/meshelium/shaders/occlusion/section_raster.mesh
//   common/src/main/resources/assets/meshelium/shaders/occlusion/box.frag

enable wgpu_mesh_shader;



struct MesheliumScene {
    model_view_proj_mat: mat4x4<f32>,
    scene_misc: vec4<f32>,
    frustum_planes: array<vec4<f32>, 6>,
    camera_chunk: vec4<i32>,
    cull_misc: vec4<f32>,
}



struct OccRegion {
    origin: vec4<f32>,
    info: vec4<u32>,
}



struct OccPush {
    frame_stamp: u32,
    inflate_k: f32,
    near_r: f32,
    diag_base: u32,
}



@group(0) @binding(0) var<storage, read> occ_regions: array<OccRegion>;
@group(0) @binding(1) var<uniform> scene: MesheliumScene;
@group(0) @binding(3) var<storage, read_write> stamp_out: array<atomic<u32>>;
@group(0) @binding(4) var<storage, read> region_stamps: array<u32>;
@group(0) @binding(5) var<storage, read> section_records: array<vec4<i32>>;
var<immediate> push: OccPush;



struct BoxVertex {
    @builtin(position) clip: vec4<f32>,
}



struct BoxPrimitive {
    @builtin(triangle_indices) indices: vec3<u32>,
    @per_primitive @location(0) @interpolate(flat) box_id: u32,
}



struct BoxMeshOutput {
    @builtin(vertex_count) vertex_count: u32,
    @builtin(primitive_count) primitive_count: u32,
    @builtin(vertices) vertices: array<BoxVertex, 8>,
    @builtin(primitives) primitives: array<BoxPrimitive, 12>,
}
var<workgroup> box_out: BoxMeshOutput;



const OCC_FLAT_KAPPA: f32 = 1.0 / 65536.0;
const BOX_INFLATE: f32 = 0.1;
const BOX_TRIS = array<vec3<u32>, 12>(
    vec3<u32>(0u, 1u, 2u), vec3<u32>(1u, 3u, 2u),
    vec3<u32>(0u, 2u, 6u), vec3<u32>(6u, 4u, 0u),
    vec3<u32>(0u, 4u, 5u), vec3<u32>(5u, 1u, 0u),
    vec3<u32>(1u, 5u, 7u), vec3<u32>(7u, 3u, 1u),
    vec3<u32>(4u, 6u, 7u), vec3<u32>(7u, 5u, 4u),
    vec3<u32>(2u, 7u, 6u), vec3<u32>(2u, 3u, 7u),
);



fn contains_camera(lo: vec3<f32>, hi: vec3<f32>) -> bool {
    return all(lo <= vec3<f32>(0.0)) && all(hi >= vec3<f32>(0.0));
}



fn count_forced(wide: bool, raw_lo: vec3<f32>, raw_hi: vec3<f32>) {
    if push.diag_base == 0u {
        return;
    }
    if wide {
        atomicAdd(&stamp_out[push.diag_base], 1u);
    }
    if contains_camera(raw_lo, raw_hi) {
        atomicAdd(&stamp_out[push.diag_base + 1u], 1u);
    }
}



fn box_corner(lo: vec3<f32>, hi: vec3<f32>, i: u32) -> vec3<f32> {
    return select(lo, hi, (vec3<u32>(i) & vec3<u32>(1u, 4u, 2u)) != vec3<u32>(0u));
}



fn flat_position(lo: vec3<f32>, hi: vec3<f32>, corner: vec3<f32>) -> vec4<f32> {
    var zmax = -1.0;
    var near_or_behind = false;
    for (var i = 0u; i < 8u; i++) {
        let cc = scene.model_view_proj_mat * vec4<f32>(box_corner(lo, hi, i), 1.0);
        if cc.z > cc.w {
            near_or_behind = true;
        } else {
            zmax = max(zmax, cc.z / cc.w);
        }
    }
    var p = scene.model_view_proj_mat * vec4<f32>(corner, 1.0);
    if near_or_behind {
        p.z = (1.0 - OCC_FLAT_KAPPA) * p.w + OCC_FLAT_KAPPA * p.z;
    } else {
        p.z = zmax * p.w;
    }
    return p;
}



fn emit_box(t: u32, raw_lo: vec3<f32>, raw_hi: vec3<f32>, id: u32) {
    var lo = raw_lo;
    var hi = raw_hi;
    if MESHELIUM_OCC_HALFRES {
        let d_far = length(max(abs(lo), abs(hi)));
        let inflate = push.inflate_k * d_far;
        lo -= inflate;
        hi += inflate;
    }
    let corner = box_corner(lo, hi, t);
    if MESHELIUM_OCC_HALFRES_FLAT {
        box_out.vertices[t].clip = flat_position(lo, hi, corner);
    } else {
        box_out.vertices[t].clip = scene.model_view_proj_mat * vec4<f32>(corner, 1.0);
    }
    var tris = BOX_TRIS;
    box_out.primitives[t].indices = tris[t];
    box_out.primitives[t].box_id = id;
    if t < 4u {
        box_out.primitives[8u + t].indices = tris[8u + t];
        box_out.primitives[8u + t].box_id = id;
    }
    if t == 0u {
        box_out.vertex_count = 8u;
        box_out.primitive_count = 12u;
        var forced = contains_camera(lo, hi);
        if MESHELIUM_OCC_HALFRES {
            forced = contains_camera(lo - push.near_r, hi + push.near_r);
            count_forced(forced, raw_lo, raw_hi);
        }
        if forced {
            _ = atomicExchange(&stamp_out[id], push.frame_stamp);
        }
    }
}



@mesh(box_out) @workgroup_size(8)
fn ms_region_raster(
    @builtin(local_invocation_index) t: u32,
    @builtin(workgroup_id) wg: vec3<u32>,
) {
    let slot = wg.x;
    let e = occ_regions[slot];
    let shifts = vec3<u32>(0u, 8u, 16u);
    let occ_min = (e.info.zzz >> shifts) & vec3<u32>(0xffu);
    let occ_max = (e.info.www >> shifts) & vec3<u32>(0xffu);
    let lo = e.origin.xyz + vec3<f32>(occ_min) * 16.0 - BOX_INFLATE;
    let hi = e.origin.xyz + (vec3<f32>(occ_max) + 1.0) * 16.0 + BOX_INFLATE;
    emit_box(t, lo, hi, slot);
}



struct OccSectionPayload {
    origin: vec3<f32>,
    region_id: u32,
}
var<task_payload> payload: OccSectionPayload;



@task @payload(payload) @workgroup_size(1)
fn ts_section_raster(@builtin(workgroup_id) wg: vec3<u32>) -> @builtin(mesh_task_size) vec3<u32> {
    let slot = wg.x;
    var count = 0u;
    if region_stamps[slot] == push.frame_stamp {
        let e = occ_regions[slot];
        payload.origin = e.origin.xyz;
        payload.region_id = e.info.x;
        count = e.info.y;
    }
    return vec3<u32>(count, 1u, 1u);
}



@mesh(box_out) @payload(payload) @workgroup_size(8)
fn ms_section_raster(
    @builtin(local_invocation_index) t: u32,
    @builtin(workgroup_id) wg: vec3<u32>,
) {
    let global_idx = payload.region_id * 256u + wg.x;
    let header = section_records[global_idx * 2u];
    if header.w == 0 {
        if t == 0u {
            box_out.vertex_count = 0u;
            box_out.primitive_count = 0u;
        }
        return;
    }
    let local_chunk = vec3<f32>((header.xyz >> vec3<u32>(8u)) & vec3<i32>(7, 3, 7));
    let gmin = vec3<f32>(header.xyz & vec3<i32>(0xf));
    let gsize = vec3<f32>((header.xyz >> vec3<u32>(4u)) & vec3<i32>(0xf));
    let lo = payload.origin + local_chunk * 16.0 + gmin - BOX_INFLATE;
    let hi = lo + gsize + 1.0 + 2.0 * BOX_INFLATE;
    emit_box(t, lo, hi, global_idx);
}



@fragment @early_depth_test(force)
fn fs_box(@per_primitive @location(0) @interpolate(flat) box_id: u32) {
    if atomicLoad(&stamp_out[box_id]) != push.frame_stamp {
        _ = atomicExchange(&stamp_out[box_id], push.frame_stamp);
    }
}
