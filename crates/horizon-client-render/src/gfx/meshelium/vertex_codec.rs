// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/TerrainVertexCodec.java
//   common/src/main/java/com/deds/meshelium/terrain/TerrainVertex.java
//   common/src/main/java/com/deds/meshelium/terrain/TerrainQuad.java

use super::quad_facing::QuadFacing;
use horizon_core::jmath::round_f32;



pub const VERTEX_STRIDE: u32 = 16;
pub const QUAD_STRIDE: u32 = 4 * VERTEX_STRIDE;
pub const POSITION_MAX_VALUE: u32 = 65536;
pub const TEXTURE_MAX_VALUE: u32 = 32768;
pub const MODEL_ORIGIN: f32 = 8.0;
pub const MODEL_RANGE: f32 = 32.0;
pub const MODEL_SCALE_INV: f32 = POSITION_MAX_VALUE as f32 / MODEL_RANGE;
pub const MODEL_SCALE: f32 = MODEL_RANGE / POSITION_MAX_VALUE as f32;
pub const LIGHT_MIN: u32 = 8;
pub const LIGHT_MAX: u32 = 248;
pub const REPEAT_STEPS: u32 = 5;
pub const MAX_REPEAT: u32 = 16;
pub const TILED_PAIR: u32 = REPEAT_STEPS * REPEAT_STEPS;
pub const TILED_UV_STEPS: f32 = 128.0;



pub type EncodedVertex = [u32; 4];
pub type EncodedQuad = [u32; 16];



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color_abgr: u32,
    pub block_light: u32,
    pub sky_light: u32,
}



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainQuad {
    pub facing: QuadFacing,
    pub translucent: bool,
    pub alpha_cutoff_index: u32,
    pub mip: bool,
    pub vertices: [TerrainVertex; 4],
    pub repeat_u: u32,
    pub repeat_v: u32,
    pub tiled: bool,
    pub layer: u16,
    pub emission: u8,
}



pub fn encode_position(v: f32) -> u32 {
    let q = ((MODEL_ORIGIN + v) * MODEL_SCALE_INV) as i32;
    q.clamp(0, 0xFFFF) as u32
}



pub fn decode_position(q: u32) -> f32 {
    (q & 0xFFFF) as f32 * MODEL_SCALE - MODEL_ORIGIN
}



pub fn encode_uv(uv: f32, steps: f32) -> u32 {
    round_f32(uv * steps) as u32 & 0xFFFF
}



pub fn clamp_light(light: u32) -> u32 {
    (light & 0xFF).clamp(LIGHT_MIN, LIGHT_MAX)
}



pub fn material_bits(alpha_cutoff_index: u32, mip: bool, repeat_u: u32, repeat_v: u32) -> u32 {
    assert!(
        alpha_cutoff_index <= 2,
        "alpha_cutoff_index must be 0..2, got {alpha_cutoff_index}"
    );
    let pair = log2_repeat(repeat_u, "repeat_u") * REPEAT_STEPS + log2_repeat(repeat_v, "repeat_v");
    (alpha_cutoff_index & 3) | (u32::from(mip) << 2) | (pair << 3)
}



fn log2_repeat(repeat: u32, what: &str) -> u32 {
    assert!(
        repeat.is_power_of_two() && repeat <= MAX_REPEAT,
        "{what} must be 1, 2, 4, 8 or 16, got {repeat}"
    );
    repeat.trailing_zeros()
}



pub fn largest_repeat(span: u32) -> u32 {
    match span {
        16.. => 16,
        8.. => 8,
        4.. => 4,
        2.. => 2,
        _ => 1,
    }
}



pub fn premultiply_color(color_abgr: u32) -> u32 {
    let brightness = (color_abgr >> 24) as f32 / 255.0;
    let r = round_f32((color_abgr & 0xFF) as f32 * brightness) as u32;
    let g = round_f32(((color_abgr >> 8) & 0xFF) as f32 * brightness) as u32;
    let b = round_f32(((color_abgr >> 16) & 0xFF) as f32 * brightness) as u32;
    r | (g << 8) | (b << 16)
}



pub fn encode_vertex(v: &TerrainVertex, material_bits: u32, uv_steps: f32) -> EncodedVertex {
    let block_light = clamp_light(v.block_light);
    let sky_light = clamp_light(v.sky_light);
    [
        encode_position(v.pos[0]) | (encode_position(v.pos[1]) << 16),
        encode_position(v.pos[2]) | ((material_bits & 0xFF) << 16) | (block_light << 24),
        premultiply_color(v.color_abgr) | (sky_light << 24),
        encode_uv(v.uv[0], uv_steps) | (encode_uv(v.uv[1], uv_steps) << 16),
    ]
}



pub fn encode_quad(quad: &TerrainQuad) -> EncodedQuad {
    let (material, uv_steps) = if quad.tiled {
        (
            material_bits(quad.alpha_cutoff_index, quad.mip, 1, 1) | (TILED_PAIR << 3),
            TILED_UV_STEPS,
        )
    } else {
        (
            material_bits(
                quad.alpha_cutoff_index,
                quad.mip,
                quad.repeat_u,
                quad.repeat_v,
            ),
            TEXTURE_MAX_VALUE as f32,
        )
    };
    let bytes = [
        material,
        u32::from(quad.layer & 0xFF),
        u32::from(quad.layer >> 8),
        u32::from(quad.emission),
    ];
    let mut dst = [0; 16];
    for i in 0..4 {
        dst[i * 4..i * 4 + 4].copy_from_slice(&encode_vertex(
            &quad.vertices[i],
            bytes[i],
            uv_steps,
        ));
    }
    dst
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn positions_truncate_and_clamp() {
        assert_eq!(encode_position(0.0), 16384);
        assert_eq!(encode_position(16.0), 49152);
        assert_eq!(encode_position(0.0625), 16512);
        assert_eq!(encode_position(0.0003), 16384);
        assert_eq!(encode_position(-9.0), 0);
        assert_eq!(encode_position(24.0), 65535);
        assert_eq!(decode_position(16384), 0.0);
        assert_eq!(decode_position(49152), 16.0);
        assert_eq!(decode_position(65535), 23.999_512);
    }



    #[test]
    fn material_bits_hold_cutoff_mip_and_repeat_pair() {
        assert_eq!(material_bits(0, false, 1, 1), 0);
        assert_eq!(material_bits(2, true, 1, 1), 6);
        assert_eq!(material_bits(0, true, 16, 16), 0xC4);
        assert_eq!(material_bits(2, true, 4, 8), 0x6E);
        assert_eq!(
            [1, 2, 3, 7, 8, 15, 16, 40].map(largest_repeat),
            [1, 2, 2, 4, 8, 8, 16, 16]
        );
    }



    #[test]
    fn colors_are_premultiplied_with_java_rounding() {
        assert_eq!(premultiply_color(0xFF33_2211), 0x0033_2211);
        assert_eq!(premultiply_color(0x80FF_FFFF), 0x0080_8080);
        assert_eq!(premultiply_color(0x0012_3456), 0);
    }



    #[test]
    fn quad_words_match_hand_computed_values() {
        let v = |x, y, z, u, v| TerrainVertex {
            pos: [x, y, z],
            uv: [u, v],
            color_abgr: 0xFF33_2211,
            block_light: 0,
            sky_light: 255,
        };
        let quad = TerrainQuad {
            facing: QuadFacing::PosY,
            translucent: false,
            alpha_cutoff_index: 2,
            mip: true,
            vertices: [
                v(0.0, 16.0, 0.0, 0.0, 0.0),
                v(0.0, 16.0, 1.0, 0.0, 1.0),
                v(1.0, 16.0, 1.0, 1.0, 1.0),
                v(1.0, 16.0, 0.0, 1.0, 0.5),
            ],
            repeat_u: 1,
            repeat_v: 1,
            tiled: false,
            layer: 0x1234,
            emission: 3,
        };
        assert_eq!(
            encode_quad(&quad),
            [
                0xC000_4000,
                0x0806_4000,
                0xF833_2211,
                0x0000_0000,
                0xC000_4000,
                0x0834_4800,
                0xF833_2211,
                0x8000_0000,
                0xC000_4800,
                0x0812_4800,
                0xF833_2211,
                0x8000_8000,
                0xC000_4800,
                0x0803_4000,
                0xF833_2211,
                0x4000_8000,
            ]
        );
        let tiled = TerrainQuad {
            repeat_u: 7,
            repeat_v: 3,
            tiled: true,
            ..quad
        };
        let words = encode_quad(&tiled);
        assert_eq!((words[1] >> 16) & 0xFF, 0xCE);
        assert_eq!((words[3], words[11]), (0, 0x0080_0080));
    }
}
