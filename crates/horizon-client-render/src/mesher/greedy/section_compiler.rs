// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/mixin/client/SectionCompilerMixin.java (the emission of merged quads)
// Not translated: supportsMergedShader (sprites of 16, 32 or 64 pixels), which Horizon's texture arrays do not need.
// decoders_read_merged is a limit of Horizon's mesh shaders, not of the mod.
use super::super::{
    Mesher, QuadLook, SectionMesh, TerrainVertex, Tints, emitting, giving_off, lighting as light,
    pack_coords, packed, standard_uv,
};
use super::face_layer_cache::{FaceAppearance, GreedyFaceLayerCache};
use super::greedy_mesher::{FaceMask, GreedyQuad, SECTION_SIZE, index};
use super::lighting::{self, SubQuadLighting, Surface};
use super::record;
use crate::models::catalog::QuadShape;
use horizon_assets::model::Direction as ModelDirection;



const LIGHT_STEP: i32 = 4;



#[derive(Clone, Copy)]
struct SubQuad {
    off_u: i32,
    off_v: i32,
    sub_w: i32,
    sub_h: i32,
}



pub(super) fn emit_greedy_quads(
    mesher: &Mesher,
    pad: &super::super::Padded,
    tints: &mut Tints,
    out: &mut SectionMesh,
    cache: &GreedyFaceLayerCache,
    shapes: &[QuadShape; 6],
    visible_faces: &[FaceMask; 6],
    merged: &[GreedyQuad],
    aggressive: bool,
) {
    for quad in merged {
        let face = ModelDirection::ALL[usize::from(quad.face)];
        let info = &mesher.tables.info[quad.state as usize];
        let layers = cache.resolve(quad.state);
        let face_layers = &layers.faces[face as usize];
        let surface = Surface {
            tables: mesher.tables,
            pad,
            shape: &shapes[face as usize],
            shade: light::Shade::of(
                mesher.nether_shading,
                face,
                true,
                mesher.shader_pack_lighting,
            ),
            info,
            id: quad.state,
            face,
            smooth: mesher.smooth_lighting && info.emission == 0 && layers.ambient_occlusion,
            nether: mesher.nether_shading,
            aggressive,
            looks: mesher.looks,
            layers: face_layers,
        };
        let mergeable = face_layers.iter().all(|l| decoders_read_merged(l.layer));
        let uniform = mergeable
            && face_layers.iter().all(|l| {
                lighting::is_uniform_quad(&surface, tints, quad, LIGHT_STEP, l.tint_index)
            });
        for face_layer in face_layers {
            if mergeable {
                emit_greedy_quad(
                    out,
                    &surface,
                    tints,
                    quad,
                    face_layer,
                    &visible_faces[face as usize],
                    uniform,
                );
            } else {
                let whole = SubQuad {
                    off_u: 0,
                    off_v: 0,
                    sub_w: i32::from(quad.width),
                    sub_h: i32::from(quad.height),
                };
                emit_tiled_quads(out, &surface, tints, quad, whole, face_layer);
            }
        }
        for face_layer in face_layers {
            let layer = face_layer.layer & !super::super::OPAQUE_LAYER;
            if mesher.tables.is_animated(layer) {
                out.note_sprite_layer(layer);
            }
        }
    }
}



fn decoders_read_merged(layer: u16) -> bool {
    layer & super::super::OPAQUE_LAYER != 0 || !super::super::meshlet::packing_meshlets()
}



fn emit_greedy_quad(
    out: &mut SectionMesh,
    surface: &Surface,
    tints: &mut Tints,
    quad: &GreedyQuad,
    face_layer: &FaceAppearance,
    visible: &FaceMask,
    uniform: bool,
) {
    let (w, h) = (i32::from(quad.width), i32::from(quad.height));
    if w == 1 && h == 1 || uniform {
        let skirt_mask = if w == 1 && h == 1 {
            0
        } else {
            compute_skirt_mask(visible, quad)
        };
        let whole = SubQuad {
            off_u: 0,
            off_v: 0,
            sub_w: w,
            sub_h: h,
        };
        emit_sub_quad(out, surface, tints, quad, whole, face_layer, skirt_mask);
        return;
    }
    let skirt_mask = compute_skirt_mask(visible, quad);
    for off_v in (0..h).step_by(LIGHT_STEP as usize) {
        for off_u in (0..w).step_by(LIGHT_STEP as usize) {
            let sub = SubQuad {
                off_u,
                off_v,
                sub_w: LIGHT_STEP.min(w - off_u),
                sub_h: LIGHT_STEP.min(h - off_v),
            };
            emit_sub_quad(out, surface, tints, quad, sub, face_layer, skirt_mask);
        }
    }
}



pub(super) fn compute_skirt_mask(visible: &FaceMask, quad: &GreedyQuad) -> u8 {
    let face = ModelDirection::ALL[usize::from(quad.face)];
    let (u_start, v_start) = match face {
        ModelDirection::North | ModelDirection::South => (quad.x, quad.y),
        ModelDirection::West | ModelDirection::East => (quad.z, quad.y),
        ModelDirection::Down | ModelDirection::Up => (quad.x, quad.z),
    };
    let size = SECTION_SIZE as u8;
    let (w, h) = (i32::from(quad.width), i32::from(quad.height));
    let mut mask = 0;
    if u_start == 0 || (0..h).any(|v| cell_visible(visible, quad, -1, v)) {
        mask |= 1;
    }
    if u_start + quad.width == size || (0..h).any(|v| cell_visible(visible, quad, w, v)) {
        mask |= 2;
    }
    if v_start == 0 || (0..w).any(|u| cell_visible(visible, quad, u, -1)) {
        mask |= 4;
    }
    if v_start + quad.height == size || (0..w).any(|u| cell_visible(visible, quad, u, h)) {
        mask |= 8;
    }
    mask
}



fn cell_visible(visible: &FaceMask, quad: &GreedyQuad, u: i32, v: i32) -> bool {
    let face = ModelDirection::ALL[usize::from(quad.face)];
    let at = lighting::tile_position(face, [quad.x, quad.y, quad.z].map(i32::from), u, v);
    if at.iter().any(|c| !(0..SECTION_SIZE as i32).contains(c)) {
        return false;
    }
    let [x, y, z] = at.map(|c| c as usize);
    visible.get(index(x, y, z))
}



fn emit_sub_quad(
    out: &mut SectionMesh,
    surface: &Surface,
    tints: &mut Tints,
    quad: &GreedyQuad,
    sub: SubQuad,
    face_layer: &FaceAppearance,
    skirt_mask: u8,
) {
    let face = surface.face;
    let q = [quad.x, quad.y, quad.z].map(i32::from);
    let s = lighting::tile_position(face, q, sub.off_u, sub.off_v);
    let corner_blocks = fill_corner_block_positions(face, s, sub.sub_w, sub.sub_h);
    let lit = lighting::compute_sub_quad_lighting_and_tint(
        surface,
        tints,
        sub.sub_w,
        sub.sub_h,
        corner_blocks,
        face_layer.tint_index,
    );
    let mut skirt = 0;
    if sub.off_u == 0 {
        skirt |= skirt_mask & 1;
    }
    if sub.off_u + sub.sub_w == i32::from(quad.width) {
        skirt |= skirt_mask & 2;
    }
    if sub.off_v == 0 {
        skirt |= skirt_mask & 4;
    }
    if sub.off_v + sub.sub_h == i32::from(quad.height) {
        skirt |= skirt_mask & 8;
    }
    let marker = (sub.sub_w > 1 || sub.sub_h > 1).then(|| record::marker(s, face, skirt));
    let v = vertices(
        surface,
        s,
        sub.sub_w,
        sub.sub_h,
        face_layer.layer,
        &lit,
        marker,
    );
    if marker.is_some()
        && !(record::representable(&v) && one_tint_a_layer(surface, tints, corner_blocks))
    {
        emit_tiled_quads(out, surface, tints, quad, sub, face_layer);
        return;
    }
    add_quad(
        out,
        surface,
        v,
        [sub.sub_w as u8, sub.sub_h as u8],
        &lit,
    );
}



fn one_tint_a_layer(surface: &Surface, tints: &mut Tints, corner_blocks: [[i32; 3]; 4]) -> bool {
    let free = !surface.looks && surface.info.tier == 0 && surface.info.emission == 0;
    free || surface.layers.iter().all(|layer| {
        let mut tint = |at| lighting::tint_color_for_tile(surface, tints, at, layer.tint_index);
        let first = tint(corner_blocks[0]);
        corner_blocks[1..].iter().all(|&at| tint(at) == first)
    })
}



fn emit_tiled_quads(
    out: &mut SectionMesh,
    surface: &Surface,
    tints: &mut Tints,
    quad: &GreedyQuad,
    sub: SubQuad,
    face_layer: &FaceAppearance,
) {
    let q = [quad.x, quad.y, quad.z].map(i32::from);
    for tv in 0..sub.sub_h {
        for tu in 0..sub.sub_w {
            let at = lighting::tile_position(surface.face, q, sub.off_u + tu, sub.off_v + tv);
            let lit = lighting::compute_sub_quad_lighting_and_tint(
                surface,
                tints,
                1,
                1,
                [at; 4],
                face_layer.tint_index,
            );
            let v = vertices(surface, at, 1, 1, face_layer.layer, &lit, None);
            add_quad(out, surface, v, [1, 1], &lit);
        }
    }
}



fn vertices(
    surface: &Surface,
    at: [i32; 3],
    w: i32,
    h: i32,
    layer: u16,
    lit: &SubQuadLighting,
    marker: Option<[u16; 2]>,
) -> [TerrainVertex; 4] {
    let corners = fill_corners(surface.face, at, w, h);
    std::array::from_fn(|i| {
        let color = light::tinted(lit.gray[i], lit.tint[i]);
        let color = giving_off(emitting(color, surface.info.tier), surface.info.emission);
        let uv = marker.unwrap_or_else(|| {
            let local = std::array::from_fn(|k| (corners[i][k] - at[k]) as f32);
            standard_uv(surface.face, local)
                .map(|v| super::super::round_to_u16(v * super::super::UV_STEPS))
        });
        TerrainVertex::packed_uv(
            corners[i].map(|c| c as f32),
            uv,
            layer,
            color,
            pack_coords(lit.lightmap[i]),
        )
    })
}



fn add_quad(
    out: &mut SectionMesh,
    surface: &Surface,
    v: [TerrainVertex; 4],
    size: [u8; 2],
    lit: &SubQuadLighting,
) {
    let i = out.solid.len() / 4;
    out.solid.extend(v);
    if out.solid_tints.len() != i {
        out.solid_tints.resize(i, packed::UNKNOWN_TINT);
    }
    out.solid_tints.push(lit.tint[0]);
    if surface.looks {
        out.solid_looks.resize(i, QuadLook::default());
        out.solid_looks.push(QuadLook::new(
            lit.tint[0],
            surface.shade.by,
            surface.face as u32,
            lit.brightness,
        ));
    }
    if size != [1, 1] {
        out.solid_greedy.resize(i, [1, 1]);
        out.solid_greedy.push(size);
    }
}



fn fill_corner_block_positions(face: ModelDirection, q: [i32; 3], w: i32, h: i32) -> [[i32; 3]; 4] {
    CORNER_UV_SIDES[face as usize].map(|[u, v]| {
        lighting::tile_position(
            face,
            q,
            if u > 0 { w - 1 } else { 0 },
            if v > 0 { h - 1 } else { 0 },
        )
    })
}



pub(super) fn fill_corners(face: ModelDirection, q: [i32; 3], w: i32, h: i32) -> [[i32; 3]; 4] {
    let mut plane = q;
    plane[[1, 1, 2, 2, 0, 0][face as usize]] += face as i32 & 1;
    CORNER_UV_SIDES[face as usize].map(|[u, v]| {
        lighting::tile_position(
            face,
            plane,
            if u > 0 { w } else { 0 },
            if v > 0 { h } else { 0 },
        )
    })
}



pub(super) const CORNER_UV_SIDES: [[[i8; 2]; 4]; 6] = [
    [[-1, -1], [1, -1], [1, 1], [-1, 1]],
    [[-1, 1], [1, 1], [1, -1], [-1, -1]],
    [[1, -1], [-1, -1], [-1, 1], [1, 1]],
    [[-1, -1], [1, -1], [1, 1], [-1, 1]],
    [[-1, -1], [1, -1], [1, 1], [-1, 1]],
    [[1, -1], [-1, -1], [-1, 1], [1, 1]],
];
