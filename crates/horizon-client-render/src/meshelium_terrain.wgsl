// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/resources/assets/meshelium/shaders/terrain.task
//   common/src/main/resources/assets/meshelium/shaders/terrain.mesh
//   common/src/main/resources/assets/meshelium/shaders/terrain.frag

struct MesheliumScene {
    model_view_proj_mat: mat4x4<f32>,
    scene_misc: vec4<f32>,
    frustum_planes: array<vec4<f32>, 6>,
    camera_chunk: vec4<i32>,
    cull_misc: vec4<f32>,
}



struct MesheliumPush {
    origin_rel_camera: vec3<f32>,
    region_index: u32,
    mask_slot: u32,
    vis_mode: u32,
    frame_stamp: u32,
    stats_flags: u32,
}



struct MesheliumDirectPush {
    origin_rel_camera: vec3<f32>,
    first_quad: u32,
    quad_count: u32,
    gate_index: u32,
    frame_stamp: u32,
    pad: u32,
}



@group(1) @binding(1) var<uniform> meshelium_scene: MesheliumScene;
@group(1) @binding(7) var<storage, read> section_records: array<vec4<i32>>;
@group(1) @binding(8) var<storage, read> vis_masks: array<vec4<u32>>;
@group(1) @binding(9) var<storage, read> prev_stamps: array<u32>;
@group(1) @binding(10) var<storage, read> cur_stamps: array<u32>;
@group(1) @binding(11) var<storage, read_write> occ_stats: array<atomic<u32>, 4>;
var<immediate> meshelium_push: MesheliumPush;
var<immediate> meshelium_direct_push: MesheliumDirectPush;



struct MesheliumSectionTask {
    group_end: u32,
    pos_and_count: u32,
    pad: vec2<u32>,
    bin_ia: vec4<u32>,
    bin_ib: vec4<u32>,
    bin_va: vec4<u32>,
    bin_vb: vec4<u32>,
}



struct MesheliumTaskPayload {
    sections: array<MesheliumSectionTask, MESHELIUM_TASK_WG_SIZE>,
}
var<task_payload> payload: MesheliumTaskPayload;



fn meshelium_in_frustum(lo: vec3<f32>, hi: vec3<f32>) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let plane = meshelium_scene.frustum_planes[i];
        let p = select(lo, hi, plane.xyz >= vec3<f32>(0.0));
        if dot(plane.xyz, p) < -plane.w {
            return false;
        }
    }
    return true;
}



fn put_bin(idx: ptr<function, u32>, last_index: ptr<function, u32>, abs_start: u32, len: u32, t: u32) {
    let id = *idx;
    *idx = id + 1u;
    if id < 4u {
        payload.sections[t].bin_ia[id] = *last_index + len;
        payload.sections[t].bin_va[id] = abs_start;
    } else {
        payload.sections[t].bin_ib[id - 4u] = *last_index + len;
        payload.sections[t].bin_vb[id - 4u] = abs_start;
    }
    *last_index += len;
}



fn meshelium_section_groups(slot: u32, t: u32) -> u32 {
    let record_base = (meshelium_push.region_index * 256u + slot) * 2u;
    let header = section_records[record_base];
    if header.w == 0 {
        return 0u;
    }
    let chunk = vec3<i32>(header.x >> 8u, (header.y << 15u) >> 23u, header.z >> 8u);
    let pos_key = u32(((chunk.y & 3) << 6u) | ((chunk.z & 7) << 3u) | (chunk.x & 7));
    var visible = true;
    if meshelium_push.vis_mode == 0u {
        if meshelium_push.mask_slot != 0xffffffffu {
            let words = vis_masks[meshelium_push.mask_slot * 2u + (pos_key >> 7u)];
            visible = ((words[(pos_key >> 5u) & 3u] >> (pos_key & 31u)) & 1u) != 0u;
        }
    } else {
        let gidx = meshelium_push.region_index * 256u + slot;
        let prev_fresh = prev_stamps[gidx] == meshelium_push.frame_stamp - 1u;
        if meshelium_push.vis_mode == 1u {
            visible = prev_fresh;
        } else {
            visible = cur_stamps[gidx] == meshelium_push.frame_stamp && !prev_fresh;
        }
    }
    if !visible {
        return 0u;
    }
    let lo = meshelium_push.origin_rel_camera
        + vec3<f32>(f32(pos_key & 7u), f32(pos_key >> 6u), f32((pos_key >> 3u) & 7u)) * 16.0
        - 0.5;
    if !meshelium_in_frustum(lo, lo + 17.0) {
        return 0u;
    }
    let rel = chunk - meshelium_scene.camera_chunk.xyz;
    let ranges = bitcast<vec4<u32>>(section_records[record_base + 1u]);
    let base = u32(header.w);
    var fr = ranges.w >> 16u;
    var idx = 0u;
    var last_index = 0u;
    payload.sections[t].bin_ia = vec4<u32>(0u);
    payload.sections[t].bin_ib = vec4<u32>(0u);
    var delta = ranges.x & 0xffffu;
    if rel.x <= 0 && delta > 0u { put_bin(&idx, &last_index, base + fr, delta, t); }
    fr += delta;
    delta = ranges.x >> 16u;
    if rel.y <= 0 && delta > 0u { put_bin(&idx, &last_index, base + fr, delta, t); }
    fr += delta;
    delta = ranges.y & 0xffffu;
    if rel.z <= 0 && delta > 0u { put_bin(&idx, &last_index, base + fr, delta, t); }
    fr += delta;
    delta = ranges.y >> 16u;
    if rel.x >= 0 && delta > 0u { put_bin(&idx, &last_index, base + fr, delta, t); }
    fr += delta;
    delta = ranges.z & 0xffffu;
    if rel.y >= 0 && delta > 0u { put_bin(&idx, &last_index, base + fr, delta, t); }
    fr += delta;
    delta = ranges.z >> 16u;
    if rel.z >= 0 && delta > 0u { put_bin(&idx, &last_index, base + fr, delta, t); }
    fr += delta;
    delta = ranges.w & 0xffffu;
    let plant_cull_center = lo + 8.5;
    if delta > 0u && dot(plant_cull_center, plant_cull_center) <= meshelium_scene.cull_misc.x {
        put_bin(&idx, &last_index, base + fr, delta, t);
    }
    if last_index == 0u {
        return 0u;
    }
    payload.sections[t].pos_and_count = (last_index << 8u) | pos_key;
    if (meshelium_push.stats_flags & 1u) != 0u {
        atomicAdd(&occ_stats[meshelium_push.vis_mode], 1u);
    }
    return (last_index + MESHELIUM_WG_SIZE - 1u) / MESHELIUM_WG_SIZE;
}



@task @payload(payload) @workgroup_size(MESHELIUM_TASK_WG_SIZE)
fn ts_meshelium_terrain(
    @builtin(local_invocation_index) t: u32,
    @builtin(workgroup_id) wg: vec3<u32>,
) -> @builtin(mesh_task_size) vec3<u32> {
    payload.sections[t].group_end =
        meshelium_section_groups(wg.x * MESHELIUM_TASK_WG_SIZE + t, t);
    workgroupBarrier();
    if t == 0u {
        var sum = 0u;
        for (var i = 0u; i < MESHELIUM_TASK_WG_SIZE; i++) {
            sum += payload.sections[i].group_end;
            payload.sections[i].group_end = sum;
        }
    }
    workgroupBarrier();
    return vec3<u32>(payload.sections[MESHELIUM_TASK_WG_SIZE - 1u].group_end, 1u, 1u);
}



struct MesheliumVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) vertex_color: vec4<f32>,
    @location(1) tex_fog: vec4<f32>,
}



struct MesheliumPrimitive {
    @builtin(triangle_indices) indices: vec3<u32>,
    @location(2) @per_primitive @interpolate(flat) material_bits: vec2<u32>,
    @location(3) @per_primitive @interpolate(flat) sprite_rect: vec4<f32>,
}



struct MesheliumWire {
    @builtin(position) clip: vec4<f32>,
    @location(0) vertex_color: vec4<f32>,
    @location(1) tex_fog: vec4<f32>,
    @location(2) @per_primitive @interpolate(flat) material_bits: vec2<u32>,
    @location(3) @per_primitive @interpolate(flat) sprite_rect: vec4<f32>,
}



struct MesheliumMeshOutput {
    @builtin(vertex_count) vertex_count: u32,
    @builtin(primitive_count) primitive_count: u32,
    @builtin(vertices) vertices: array<MesheliumVertex, MESHELIUM_MAX_VERTICES>,
    @builtin(primitives) primitives: array<MesheliumPrimitive, MESHELIUM_MAX_PRIMITIVES>,
}
var<workgroup> meshelium_out: MesheliumMeshOutput;



fn decode_vertex_position(v: vec4<u32>) -> vec3<f32> {
    let p = vec3<u32>(v.x & 0xffffu, v.x >> 16u, v.y & 0xffffu);
    return vec3<f32>(p) * (32.0 / 65536.0) - 8.0;
}



fn decode_vertex_color(v: vec4<u32>) -> vec3<f32> {
    let rgb = (vec3<u32>(v.z) >> vec3<u32>(0u, 8u, 16u)) & vec3<u32>(0xffu);
    return vec3<f32>(rgb) * (1.0 / 255.0);
}



fn decode_vertex_uv(v: vec4<u32>, tiled: bool) -> vec2<f32> {
    return vec2<f32>(vec2<u32>(v.w & 0xffffu, v.w >> 16u))
        * select(1.0 / 32768.0, 1.0 / 128.0, tiled);
}



fn meshelium_repeat_pair(material_bits: u32) -> u32 {
    return (material_bits & 0xffu) >> 3u;
}



fn meshelium_vertex_color(v: vec4<u32>, pos: vec3<f32>) -> vec4<f32> {
    let light = vec2<f32>(vec2<u32>(v.y >> 24u, v.z >> 24u)) - 8.0;
    let block = max(light.x, dynamic_block_light(pos));
    let color = decode_vertex_color(v);
    let lit = vec4<f32>(color, 1.0) * sample_lightmap(light.y / 16.0, block / 16.0);
    if globals.colored_count.x > 0u {
        return vec4<f32>(min(lit.rgb + color * native_colored_light(pos), vec3<f32>(1.0)), lit.a);
    }
    return lit;
}



fn meshelium_emissive_layer(layer: u32) -> u32 {
    for (var i = 0u; i < min(globals.emissive_count.x, 128u); i++) {
        let pair = globals.emissive_layers[i];
        if pair.x == layer {
            return pair.y;
        }
        if pair.x > layer {
            break;
        }
    }
    return 0xffffffffu;
}



fn meshelium_emit_quad(slot: u32, quad: u32, origin: vec3<f32>) {
    let vert_base = slot * 4u;
    var vs: array<vec4<u32>, 4>;
    var uv_min = vec2<f32>(1.0e9);
    var uv_max = vec2<f32>(-1.0e9);
    for (var i = 0u; i < 4u; i++) {
        vs[i] = meshelium_fetch_vertex(quad, i);
    }
    let repeat_pair = meshelium_repeat_pair(vs[0].y >> 16u);
    let tiled = repeat_pair == MESHELIUM_TILED_PAIR;
    for (var i = 0u; i < 4u; i++) {
        let uv = decode_vertex_uv(vs[i], tiled);
        uv_min = min(uv_min, uv);
        uv_max = max(uv_max, uv);
    }
    let layer = ((vs[1].y >> 16u) & 0xffu) | ((vs[2].y >> 8u) & 0xff00u);
    let emission = (vs[3].y >> 16u) & 0xffu;
    let material_bits = vec2<u32>(
        ((vs[0].y >> 16u) & 0xffu) | (layer << 8u) | (emission << 24u),
        meshelium_emissive_layer(layer),
    );
    let sub_pixel_center = origin + 8.0;
    let sub_pixel_armed =
        dot(sub_pixel_center, sub_pixel_center) > meshelium_scene.cull_misc.y;
    var sub_pixel_front = true;
    var clip_first = vec4<f32>(0.0);
    var px_min = vec2<f32>(0.0);
    var px_max = vec2<f32>(0.0);
    for (var i = 0u; i < 4u; i++) {
        let v = vs[i];
        let pos = decode_vertex_position(v) + origin;
        let clip_pos = globals.view_proj * vec4<f32>(world_warp_point(pos), 1.0);
        if sub_pixel_armed {
            sub_pixel_front = sub_pixel_front && clip_pos.w > 0.0;
            let px = (clip_pos.xy / clip_pos.w * 0.5 + 0.5) * meshelium_scene.cull_misc.zw;
            if i == 0u {
                clip_first = clip_pos;
                px_min = px;
                px_max = px;
            } else {
                px_min = min(px_min, px);
                px_max = max(px_max, px);
            }
        }
        let eye = pos - globals.view_origin.xyz;
        let color = meshelium_vertex_color(v, pos);
        let distances = vec2<f32>(length(eye), max(length(eye.xz), abs(eye.y)));
        let merged = repeat_pair != 0u;
        meshelium_out.vertices[vert_base + i] = MesheliumVertex(
            clip_pos,
            vec4<f32>(color.rgb, select(color.a, eye.z, merged)),
            vec4<f32>(decode_vertex_uv(v, tiled), select(distances, eye.xy, merged)),
        );
    }
    if sub_pixel_armed && sub_pixel_front && all(round(px_min) == round(px_max)) {
        meshelium_out.vertices[vert_base + 1u].clip = clip_first;
        meshelium_out.vertices[vert_base + 2u].clip = clip_first;
        meshelium_out.vertices[vert_base + 3u].clip = clip_first;
    }
    let sprite_rect = vec4<f32>(uv_min, uv_max);
    meshelium_out.primitives[slot * 2u] = MesheliumPrimitive(
        vec3<u32>(vert_base, vert_base + 1u, vert_base + 2u), material_bits, sprite_rect);
    meshelium_out.primitives[slot * 2u + 1u] = MesheliumPrimitive(
        vec3<u32>(vert_base + 2u, vert_base + 3u, vert_base), material_bits, sprite_rect);
}



@mesh(meshelium_out) @payload(payload) @workgroup_size(MESHELIUM_WG_SIZE)
fn ms_meshelium_terrain(
    @builtin(local_invocation_index) t: u32,
    @builtin(workgroup_id) wg: vec3<u32>,
) {
    let g = wg.x;
    var lo = 0u;
    var hi = MESHELIUM_TASK_WG_SIZE - 1u;
    while lo < hi {
        let mid = (lo + hi) >> 1u;
        if payload.sections[mid].group_end > g {
            hi = mid;
        } else {
            lo = mid + 1u;
        }
    }
    let s = lo;
    var g_start = 0u;
    if s > 0u {
        g_start = payload.sections[s - 1u].group_end;
    }
    let local_group = g - g_start;
    let pc = payload.sections[s].pos_and_count;
    let section_quads = pc >> 8u;
    let wg_quads = min(MESHELIUM_WG_SIZE, section_quads - local_group * MESHELIUM_WG_SIZE);
    let origin = meshelium_push.origin_rel_camera
        + vec3<f32>(f32(pc & 7u), f32((pc >> 6u) & 3u), f32((pc >> 3u) & 7u)) * 16.0;
    meshelium_out.vertex_count = wg_quads * 4u;
    meshelium_out.primitive_count = wg_quads * 2u;
    if t >= wg_quads {
        return;
    }
    let idx = local_group * MESHELIUM_WG_SIZE + t;
    var prev_end = 0u;
    var quad = 0u;
    var found = false;
    for (var r = 0u; r < 8u; r++) {
        var end = 0u;
        var start = 0u;
        if r < 4u {
            end = payload.sections[s].bin_ia[r];
            start = payload.sections[s].bin_va[r];
        } else {
            end = payload.sections[s].bin_ib[r - 4u];
            start = payload.sections[s].bin_vb[r - 4u];
        }
        if !found && idx < end {
            quad = start + (idx - prev_end);
            found = true;
        }
        prev_end = max(prev_end, end);
    }
    meshelium_emit_quad(t, quad, origin);
}



@mesh(meshelium_out) @workgroup_size(MESHELIUM_WG_SIZE)
fn ms_meshelium_direct(
    @builtin(local_invocation_index) t: u32,
    @builtin(workgroup_id) wg: vec3<u32>,
) {
    let wg_base = wg.x * MESHELIUM_WG_SIZE;
    let wg_quads = min(MESHELIUM_WG_SIZE, meshelium_direct_push.quad_count - wg_base);
    meshelium_out.vertex_count = wg_quads * 4u;
    meshelium_out.primitive_count = wg_quads * 2u;
    if t >= wg_quads {
        return;
    }
    meshelium_emit_quad(t, meshelium_direct_push.first_quad + wg_base + t,
        meshelium_direct_push.origin_rel_camera);
}



var<workgroup> meshelium_visible: u32;



fn meshelium_translucent_gate() -> u32 {
    let gate_index = meshelium_direct_push.gate_index;
    if gate_index == 0xffffffffu {
        return 1u;
    }
    let idx = gate_index & 0xfffffu;
    let header = section_records[idx * 2u];
    if header.w == 0 {
        return 1u;
    }
    let chunk = vec3<i32>(header.x >> 8u, (header.y << 15u) >> 23u, header.z >> 8u);
    let pk = u32(((chunk.y & 3) << 6u) | ((chunk.z & 7) << 3u) | (chunk.x & 7));
    if pk != (gate_index >> 20u) {
        return 1u;
    }
    return select(0u, 1u, cur_stamps[idx] == meshelium_direct_push.frame_stamp);
}



@mesh(meshelium_out) @workgroup_size(MESHELIUM_WG_SIZE)
fn ms_meshelium_translucent(
    @builtin(local_invocation_index) t: u32,
    @builtin(workgroup_id) wg: vec3<u32>,
) {
    if t == 0u {
        meshelium_visible = meshelium_translucent_gate();
    }
    workgroupBarrier();
    let base = wg.x * MESHELIUM_TRANS_QUADS;
    var wg_quads = 0u;
    if meshelium_visible != 0u {
        wg_quads = min(MESHELIUM_TRANS_QUADS, meshelium_direct_push.quad_count - base);
    }
    meshelium_out.vertex_count = wg_quads * 4u;
    meshelium_out.primitive_count = wg_quads * 2u;
    for (var q = t; q < wg_quads; q += MESHELIUM_WG_SIZE) {
        meshelium_emit_quad(q, meshelium_direct_push.first_quad + base + q,
            meshelium_direct_push.origin_rel_camera);
    }
}



fn meshelium_fogged(in: MesheliumWire) -> MesheliumWire {
    if meshelium_repeat_pair(in.material_bits.x) == 0u {
        return in;
    }
    let eye = vec3<f32>(in.tex_fog.zw, in.vertex_color.a);
    return MesheliumWire(
        in.clip,
        vec4<f32>(in.vertex_color.rgb, 1.0),
        vec4<f32>(in.tex_fog.xy, length(eye), max(length(eye.xz), abs(eye.y))),
        in.material_bits,
        in.sprite_rect,
    );
}



struct MesheliumSample {
    uv: vec2<f32>,
    texel: vec4<f32>,
    color: vec4<f32>,
    du: vec2<f32>,
    dv: vec2<f32>,
}



fn meshelium_sample(in: MesheliumWire) -> MesheliumSample {
    var uv = in.tex_fog.xy;
    var du = dpdx(uv);
    var dv = dpdy(uv);
    let repeat_pair = meshelium_repeat_pair(in.material_bits.x);
    if repeat_pair != 0u && repeat_pair != MESHELIUM_TILED_PAIR {
        let repeat = vec2<f32>(vec2<u32>(1u) << vec2<u32>(repeat_pair / 5u, repeat_pair % 5u));
        let uv_min = in.sprite_rect.xy;
        let span = max(in.sprite_rect.zw - uv_min, vec2<f32>(1.0e-9));
        let scaled = (uv - uv_min) / span * repeat;
        du *= repeat;
        dv *= repeat;
        uv = uv_min + fract(scaled) * span;
    }
    let texel = sprite_at(uv, (in.material_bits.x >> 8u) & 0xffffu, du, dv);
    return MesheliumSample(uv, texel, texel * in.vertex_color, du, dv);
}



fn meshelium_discarded(in: MesheliumWire, alpha: f32) -> bool {
    return alpha < vec3<f32>(0.0, 0.1, 0.5)[in.material_bits.x & 3u];
}



fn meshelium_finish(in: MesheliumWire, s: MesheliumSample) -> vec4<f32> {
    let out = TerrainOut(in.clip, s.uv, (in.material_bits.x >> 8u) & 0xffffu,
        in.vertex_color, in.tex_fog.z, in.tex_fog.w, in.material_bits.x >> 24u, 0u,
        vec3<f32>(0.0), 1.0, 0.0, in.material_bits.y);
    return solid_finish(out, s.texel, s.color, s.du, s.dv);
}



@fragment fn fs_meshelium_terrain(wire: MesheliumWire) -> @location(0) vec4<f32> {
    let in = meshelium_fogged(wire);
    let s = meshelium_sample(in);
    if meshelium_discarded(in, s.color.a) {
        discard;
    }
    return meshelium_finish(in, s);
}



@fragment fn fs_meshelium_translucent(in: MesheliumWire) -> @location(0) vec4<f32> {
    let s = meshelium_sample(in);
    if meshelium_discarded(in, s.color.a) {
        discard;
    }
    let finished = apply_fog(s.color, in.tex_fog.z, in.tex_fog.w);
    if HDR_WRITE_LIGHT && globals.hdr_light.w != 0.0 {
        return vec4<f32>(hdr_written(finished.rgb, 1.0, globals.hdr_settings), finished.a);
    }
    return frame_stored(finished);
}
