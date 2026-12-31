struct Glass {
    frame: vec4<f32>,
    rim: vec4<f32>,
    lens: vec4<f32>,
    shadow: vec4<f32>,
}
@group(0) @binding(0) var blurred: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> glass: Glass;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) offset: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) corner: f32,
    @location(3) veil: vec4<f32>,
    @location(4) rim: vec4<f32>,
}



@vertex fn vs_glass(
    @location(0) pos: vec2<f32>,
    @location(1) offset: vec2<f32>,
    @location(2) veil: vec4<f32>,
    @location(3) corner: f32,
    @location(4) half_size: vec2<f32>,
    @location(5) rim: vec4<f32>,
) -> Out {
    let p = pos * glass.frame.z / glass.frame.xy;
    var out: Out;
    out.clip = vec4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    out.offset = offset;
    out.half_size = half_size;
    out.corner = corner;
    out.veil = veil;
    out.rim = rim;
    return out;
}



fn rounded(p: vec2<f32>, half_size: vec2<f32>, corner: f32) -> f32 {
    let q = abs(p) - half_size + vec2(corner);
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - corner;
}

fn outward(p: vec2<f32>, half_size: vec2<f32>, corner: f32) -> vec2<f32> {
    let q = abs(p) - half_size + vec2(corner);
    let side = select(vec2(0.0, 1.0), vec2(1.0, 0.0), q.x > q.y);
    let bow = max(q, vec2(1e-4));
    let normal = select(side, bow / length(bow), min(q.x, q.y) > 0.0);
    return normal * select(vec2(-1.0), vec2(1.0), p >= vec2(0.0));
}

fn speck(at: vec2<u32>) -> f32 {
    var n = at.x * 374761393u + at.y * 668265263u;
    n = (n ^ (n >> 13u)) * 1274126177u;
    return f32((n ^ (n >> 16u)) & 0xffffu) / 65535.0;
}



@fragment fn fs_glass(in: Out) -> @location(0) vec4<f32> {
    let least = min(abs(in.half_size.x), abs(in.half_size.y));
    let corner = min(abs(in.corner), least);
    let lit = in.corner < 0.0;
    let half_size = abs(in.half_size);
    let distance = rounded(in.offset, half_size, corner);
    let pixel = max(length(vec2(dpdx(distance), dpdy(distance))), 1e-5);
    let coverage = clamp(0.5 - distance / pixel, 0.0, 1.0);
    let depth = max(-distance, 0.0);



    let bend = min(max(corner, glass.lens.y), least);
    let normal = outward(in.offset, half_size, bend);
    let near = 1.0 - clamp(depth / max(bend, 1e-3), 0.0, 1.0);
    let shift = normal * glass.lens.x * near * near * glass.frame.z;
    let seen = textureSampleLevel(blurred, samp, (in.clip.xy - shift) / glass.frame.xy, 0.0).rgb;



    let light = clamp(seen, vec3(0.0), vec3(1.0));
    let eased = light / (vec3(1.0) + light / glass.lens.z);
    let flat_pane = glass.frame.w > 0.5;
    var colour = mix(eased, in.veil.rgb, select(in.rim.a, 1.0, flat_pane));
    colour += vec3((speck(vec2<u32>(in.clip.xy)) - 0.5) * 2.0 * glass.rim.w);



    let facing = dot(normal, vec2(-0.6, -0.8));
    let glow = pow(max(facing, 0.0), 3.0) * near * near * near * glass.rim.z;
    colour = mix(colour, vec3(1.0), glow);
    let width = max(glass.rim.x, pixel) * select(1.0, 2.0, lit);
    let band = clamp((width - depth) / pixel + 0.5, 0.0, 1.0);
    let bright = select(glass.rim.y * (0.45 + 0.55 * abs(facing)), 1.0, lit);
    colour = mix(colour, in.rim.rgb, band * bright);



    let below = rounded(in.offset - vec2(0.0, glass.shadow.y), half_size, corner);
    let fall = clamp(1.0 - below / max(glass.shadow.x, 1e-3), 0.0, 1.0);
    let shade = select(0.0, glass.shadow.z, in.half_size.y < 0.0) * fall * fall;
    let solid = coverage * select(1.0, glass.shadow.w, flat_pane);
    let alpha = 1.0 - (1.0 - solid) * (1.0 - shade * (1.0 - coverage));
    let opacity = clamp(in.veil.a / max(in.rim.a, 1.0 / 255.0), 0.0, 1.0);
    let under = clamp(colour, vec3(0.0), vec3(1.0)) * solid / max(alpha, 1e-4);
    return vec4(under, alpha * opacity);
}
