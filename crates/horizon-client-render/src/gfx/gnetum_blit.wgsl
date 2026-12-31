// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce and the Gnetum contributors
// Translated from https://github.com/decce6/Gnetum
// commit 193b2c07c1760241a13e0a003ac9393e97d8beea:
// src/main/resources/assets/gnetum/shaders/position_tex.fsh
// src/main/resources/assets/gnetum/shaders/position_tex_fast.fsh
// src/main/resources/assets/gnetum/shaders/position_tex_fullscreen.vsh
@group(0) @binding(0) var front: texture_2d<f32>;
@group(0) @binding(1) var front_coverage: texture_2d<f32>;
@group(0) @binding(2) var<uniform> pixels_per_texel: vec4<f32>;



@vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return vec4(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}



fn texel(position: vec4<f32>) -> vec2<i32> {
    let last = vec2<i32>(textureDimensions(front)) - 1;
    return min(vec2<i32>(position.xy / pixels_per_texel.xy), last);
}

@fragment fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(front, texel(position), 0);
}

@fragment fn fs_fast(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let color = textureLoad(front, texel(position), 0);
    if color.a == 0.0 { discard; }
    return color;
}



struct Layered {
    @location(0) color: vec4<f32>,
    @location(1) coverage: vec4<f32>,
}

@fragment fn fs_layered(@builtin(position) position: vec4<f32>) -> Layered {
    let at = texel(position);
    let coverage = textureLoad(front_coverage, at, 0).r;
    return Layered(vec4(textureLoad(front, at, 0).rgb, coverage), vec4(coverage));
}

@fragment fn fs_layered_fast(@builtin(position) position: vec4<f32>) -> Layered {
    let at = texel(position);
    let coverage = textureLoad(front_coverage, at, 0).r;
    if coverage == 0.0 { discard; }
    return Layered(vec4(textureLoad(front, at, 0).rgb, coverage), vec4(coverage));
}
