// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) Polyfrost
// https://github.com/Polyfrost/OverflowParticles
// Commit 6a60cf1537368d935967e954e0a7488e74e3903f
// Sources: client/utils/BlendShader.kt, client/utils/ParticleBlend.kt, client/BlendedParticles.kt,
// mixin/client/Mixin_ShaderManager.java, mixin/client/Mixin_ImprovedTransparency.java,
// assets/overflowparticles/shaders/core/particle_behind.fsh
override PARTICLE_NEUTRAL: f32 = -1.0;
override PARTICLE_IS_LIGHT: bool = false;
override PARTICLE_BEHIND: bool = false;
@group(2) @binding(1) var particle_bounds: texture_2d<f32>;



fn particle_blend_color(in: Out, texel: vec4<f32>) -> vec4<f32> {
    let color = texel * vec4(in.light_fog_y.xyz, in.light_alpha);
    let f = max(linear_fog(in.back_fog_x.w, globals.fog.x, globals.fog.y),
                linear_fog(in.light_fog_y.w, globals.fog.z, globals.fog.w));
    var rgb = mix(color.rgb, globals.fog_color.rgb, f * globals.fog_color.a);
    if PARTICLE_NEUTRAL >= 0.0 { rgb = mix(vec3(PARTICLE_NEUTRAL), rgb, color.a); }
    if PARTICLE_IS_LIGHT && HDR_WRITE_LIGHT && globals.hdr_light.w != 0.0 {
        return vec4(hdr_written(rgb, 1.0, globals.hdr_settings), color.a);
    }
    return frame_stored(vec4(rgb, color.a));
}

@fragment fn fs_particle_blend(in: Out) -> @location(0) vec4<f32> {
    let texel = textureSample(atlas, atlas_sampler, in.uv_glint.xy) * in.color;
    if texel.a < 0.1 { discard; }
    return particle_blend_color(in, texel);
}

@fragment fn fs_particle_blend_side(in: Out) -> @location(0) vec4<f32> {
    let texel = textureSample(atlas, atlas_sampler, in.uv_glint.xy) * in.color;
    let nearest = textureLoad(particle_bounds, vec2<i32>(in.clip.xy), 0).g;
    if texel.a < 0.1 || (in.clip.z < nearest) != PARTICLE_BEHIND { discard; }
    return particle_blend_color(in, texel);
}
