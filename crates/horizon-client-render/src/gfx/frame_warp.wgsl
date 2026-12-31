struct Warp {
    source_from_shown: mat3x3<f32>,
}

@group(0) @binding(0) var world: texture_2d<f32>;
@group(0) @binding(1) var clamped: sampler;
@group(0) @binding(2) var<uniform> warp: Warp;

struct Shown {
    @builtin(position) clip: vec4<f32>,
    @location(0) at: vec2<f32>,
}



@vertex fn vs_main(@builtin(vertex_index) index: u32) -> Shown {
    let at = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0;
    var shown: Shown;
    shown.clip = vec4<f32>(at, 0.0, 1.0);
    shown.at = at;
    return shown;
}



@fragment fn fs_main(shown: Shown) -> @location(0) vec4<f32> {
    let source = warp.source_from_shown * vec3<f32>(shown.at, 1.0);
    let at = source.xy / source.z;
    let uv = vec2<f32>(0.5 + 0.5 * at.x, 0.5 - 0.5 * at.y);
    return textureSampleLevel(world, clamped, uv, 0.0);
}
