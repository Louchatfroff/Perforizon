// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/mixin/client/SectionCompilerMixin.java (CRACK_SKIRT, skirtCorners)
// versions/26.3/src/client/resources/assets/minecraft/shaders/core/terrain.fsh
#[cfg(test)]
use super::section_compiler::{CORNER_UV_SIDES, fill_corners};
use crate::mesher::{TerrainVertex, packed};
use horizon_assets::model::Direction as ModelDirection;



const MARKER: u16 = 0x100;
pub(crate) const FLAT: u32 = 1 << 29;
#[cfg(test)]
pub(crate) const CRACK_SKIRT: f32 = 1.0 / 128.0;
const OPAQUE: u32 = 0xFF00_0000;



pub(super) fn marker([x, y, z]: [i32; 3], face: ModelDirection, skirt: u8) -> [u16; 2] {
    [
        (x | y << 4 | z << 8) as u16 | (face as u16) << 12,
        MARKER | u16::from(skirt),
    ]
}



pub(crate) fn is_marked(quad: &[TerrainVertex; 4]) -> bool {
    quad[0].uv[1] & !15 == MARKER
}



pub(super) fn representable(quad: &[TerrainVertex; 4]) -> bool {
    let color = quad[0].color;
    (quad.iter().all(|v| v.color == color) || quad.iter().all(|v| v.color >= OPAQUE))
        && quad.iter().all(|v| packed::light12(v.light).is_some())
}



pub(crate) fn pack(quad: &[TerrainVertex; 4], [w, h]: [u8; 2]) -> Option<[u32; 6]> {
    if !representable(quad) {
        return None;
    }
    let [at, skirt] = quad[0].uv.map(u32::from);
    let color = quad.map(|v| v.color);
    let mut light = [0; 4];
    for (light, v) in light.iter_mut().zip(quad) {
        *light = packed::light12(v.light)?;
    }
    let flat = color == [color[0]; 4];
    let [w0, w1, w2] = if flat {
        [color[0], 0, 0]
    } else {
        std::array::from_fn(|i| color[i] & !OPAQUE | (color[3] >> (8 * i) & 255) << 24)
    };
    Some([
        w0,
        w1,
        w2,
        u32::from(quad[0].layer) | light[0] << 16 | (skirt & 15) << 28,
        light[1] | light[2] << 12 | (u32::from(w) - 1) << 24 | (u32::from(h) - 1) << 28,
        light[3]
            | (at & 0x7FFF) << 12
            | packed::FULL
            | packed::BOX
            | packed::MERGED
            | if flat { FLAT } else { 0 },
    ])
}



#[cfg(test)]
pub(crate) fn merged_vertex(words: &[u32; 6], corner: usize) -> (TerrainVertex, [f32; 2]) {
    let [w0, w1, w2, w3, w4, w5] = *words;
    let face = ModelDirection::ALL[(w5 >> 24 & 7) as usize];
    let at = [w5 >> 12 & 15, w5 >> 16 & 15, w5 >> 20 & 15].map(|c| c as i32);
    let (w, h) = ((w4 >> 24 & 15) as i32 + 1, (w4 >> 28) as i32 + 1);
    let mut pos = fill_corners(face, at, w, h)[corner].map(|c| c as f32);
    let axis_u = if (face as u8) >= 4 { 2 } else { 0 };
    let axis_v = if (face as u8) < 2 { 2 } else { 1 };
    let [u_side, v_side] = CORNER_UV_SIDES[face as usize][corner];
    let skirt = w3 >> 28;
    if skirt & if u_side < 0 { 1 } else { 2 } != 0 {
        pos[axis_u] += f32::from(u_side) * CRACK_SKIRT;
    }
    if skirt & if v_side < 0 { 4 } else { 8 } != 0 {
        pos[axis_v] += f32::from(v_side) * CRACK_SKIRT;
    }
    let u = if matches!(face, ModelDirection::North | ModelDirection::East) {
        17.0 - pos[axis_u]
    } else {
        1.0 + pos[axis_u]
    };
    let v = if face == ModelDirection::Up {
        1.0 + pos[axis_v]
    } else {
        17.0 - pos[axis_v]
    };
    let color = if w5 & FLAT != 0 {
        w0
    } else if corner < 3 {
        [w0, w1, w2][corner] & !OPAQUE | OPAQUE
    } else {
        w0 >> 24 | w1 >> 24 << 8 | w2 >> 24 << 16 | OPAQUE
    };
    let light = [w3 >> 16, w4, w4 >> 12, w5][corner];
    let light = ((light & 63) << 2 | (light >> 6 & 63) << 10) as u16;
    let vertex = TerrainVertex {
        pos,
        uv: [0; 2],
        layer: w3 as u16,
        light,
        color,
    };
    (vertex, [u, v])
}
