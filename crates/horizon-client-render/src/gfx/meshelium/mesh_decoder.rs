// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/host/VanillaMeshDecoder.java

use super::quad_facing::QuadFacing;
use super::vertex_codec::{TEXTURE_MAX_VALUE, TerrainQuad, TerrainVertex};
use crate::mesher::{OPAQUE_LAYER, TerrainVertex as MeshVertex};



const DOMINANCE: f32 = 0.9999;



pub fn decode_section(
    solid: &[MeshVertex],
    translucent: &[MeshVertex],
    translucent_order: Option<&[u32]>,
    out: &mut Vec<TerrainQuad>,
) {
    out.clear();
    let solid = solid.as_chunks::<4>().0;
    let translucent = translucent.as_chunks::<4>().0;
    out.reserve(solid.len() + translucent.len());
    out.extend(solid.iter().map(|quad| read_quad(quad, false)));
    match translucent_order {
        Some(order) => out.extend(
            order
                .iter()
                .map(|&q| read_quad(&translucent[q as usize], true)),
        ),
        None => out.extend(translucent.iter().map(|quad| read_quad(quad, true))),
    }
}



fn read_quad(quad: &[MeshVertex; 4], translucent: bool) -> TerrainQuad {
    let vertices = quad.each_ref().map(read_vertex);
    let layer = quad[0].layer;
    TerrainQuad {
        facing: derive_facing(&vertices),
        translucent,
        alpha_cutoff_index: material_cutoff_index(layer, translucent),
        mip: true,
        vertices,
        repeat_u: 1,
        repeat_v: 1,
        layer: layer & !OPAQUE_LAYER,
        emission: 7 - ((quad[0].color >> 24) & 7) as u8,
    }
}



fn material_cutoff_index(layer: u16, translucent: bool) -> u32 {
    if translucent {
        1
    } else if layer & OPAQUE_LAYER != 0 {
        0
    } else {
        2
    }
}



fn read_vertex(v: &MeshVertex) -> TerrainVertex {
    let block_raw = u32::from(v.light >> 8);
    let sky_raw = u32::from(v.light & 0xFF);
    TerrainVertex {
        pos: v.pos,
        uv: v.uv.map(|c| f32::from(c) / TEXTURE_MAX_VALUE as f32),
        color_abgr: v.color | 0xFF00_0000,
        block_light: (block_raw + 8).min(255),
        sky_light: (sky_raw + 8).min(255),
    }
}



pub fn derive_facing(v: &[TerrainVertex; 4]) -> QuadFacing {
    let origin = glam::Vec3::from(v[0].pos);
    let e1 = glam::Vec3::from(v[1].pos) - origin;
    let e2 = glam::Vec3::from(v[2].pos) - origin;
    let n = e1.cross(e2);
    let a = n.abs();
    let len2 = a.length_squared();
    if len2 < 1.0e-12 {
        return QuadFacing::Unassigned;
    }
    let (along, component, pos, neg) = if a.x >= a.y && a.x >= a.z {
        (a.x, n.x, QuadFacing::PosX, QuadFacing::NegX)
    } else if a.y >= a.z {
        (a.y, n.y, QuadFacing::PosY, QuadFacing::NegY)
    } else {
        (a.z, n.z, QuadFacing::PosZ, QuadFacing::NegZ)
    };
    if along * along < DOMINANCE * len2 {
        QuadFacing::Unassigned
    } else if component > 0.0 {
        pos
    } else {
        neg
    }
}



#[cfg(test)]
mod tests {
    use super::*;



    fn quad(positions: [[f32; 3]; 4], layer: u16, color: u32) -> Vec<MeshVertex> {
        positions
            .map(|pos| MeshVertex::tiled(pos, [0.0, 0.0], layer, color, 0xF050))
            .to_vec()
    }



    #[test]
    fn faces_materials_and_lights() {
        let up = [
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 0.0],
        ];
        let sloped = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 0.0],
        ];
        let mut solid = quad(up, OPAQUE_LAYER | 9, 0xFC11_2233);
        solid.extend(quad(sloped, 4, 0xFFFF_FFFF));
        let mut translucent = quad(up, 5, 0xFFFF_FFFF);
        translucent.extend(quad(up, 6, 0xFFFF_FFFF));
        let mut out = Vec::new();
        decode_section(&solid, &translucent, Some(&[1, 0]), &mut out);
        assert_eq!(
            out.iter().map(|q| q.layer).collect::<Vec<_>>(),
            [9, 4, 6, 5]
        );
        assert_eq!(
            out.iter().map(|q| q.alpha_cutoff_index).collect::<Vec<_>>(),
            [0, 2, 1, 1]
        );
        assert_eq!(out[0].facing, QuadFacing::PosY);
        assert_eq!(out[1].facing, QuadFacing::Unassigned);
        assert_eq!((out[0].emission, out[1].emission), (3, 0));
        assert_eq!(out[0].vertices[0].color_abgr, 0xFF11_2233);
        assert_eq!(out[0].vertices[0].block_light, 248);
        assert_eq!(out[0].vertices[0].sky_light, 88);
    }
}
