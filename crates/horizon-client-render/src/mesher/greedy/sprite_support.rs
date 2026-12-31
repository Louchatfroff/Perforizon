// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/client/GreedySpriteSupport.java
use super::super::{Mesher, standard_uv};
use crate::connected::TileLayer;
use crate::models::catalog::{BakedFace, BakedModel};
use horizon_assets::model::Direction as ModelDirection;



const EPSILON: f32 = 1.0e-4;



pub(super) fn supports_model_sprites(
    mesher: &Mesher,
    id: u32,
    models: &[&BakedModel],
    ctm_merging: bool,
) -> bool {
    (ctm_merging || !mesher.render.connected.matches_block(id))
        && !mesher.tables.face_pickers.names(id)
        && ModelDirection::ALL
            .into_iter()
            .all(|face| supports_face_layers(mesher, models, face, ctm_merging))
}



fn supports_face_layers(
    mesher: &Mesher,
    models: &[&BakedModel],
    face: ModelDirection,
    ctm_merging: bool,
) -> bool {
    let mut found = false;
    for quad in face_quads(models, face) {
        found = true;
        if !is_greedy_compatible(mesher, quad, ctm_merging) || !covers_block_side(quad, face) {
            return false;
        }
    }
    found
}



pub(super) fn has_standard_cube_geometry(models: &[&BakedModel]) -> bool {
    ModelDirection::ALL
        .into_iter()
        .all(|face| face_quads(models, face).all(|quad| is_full_cube_face(quad, face)))
}



pub(super) fn face_quads<'a>(
    models: &'a [&BakedModel],
    face: ModelDirection,
) -> impl Iterator<Item = &'a BakedFace> {
    let culled = models
        .iter()
        .flat_map(|m| &m.faces)
        .filter(move |f| f.quad.cull == Some(face));
    let unculled = models
        .iter()
        .flat_map(|m| &m.faces)
        .filter(move |f| f.quad.cull.is_none() && f.quad.facing == face);
    culled.chain(unculled)
}



fn is_greedy_compatible(mesher: &Mesher, face: &BakedFace, ctm_merging: bool) -> bool {
    let q = &face.quad;
    let tile = TileLayer::Layer {
        layer: face.layer as u16,
        translucent: face.translucent,
        opaque: face.opaque,
    };
    !mesher.translucent(tile)
        && face.fusion.is_none()
        && (ctm_merging || !mesher.render.connected.matches_tile(face.layer))
        && q.light == [0; 2]
        && q.color.is_none()
        && q.ambient_occlusion.is_none()
        && q.shade
        && q.shade_direction_override.is_none()
}



fn covers_block_side(face: &BakedFace, facing: ModelDirection) -> bool {
    let corners = |points: [[f32; 2]; 4]| {
        points.iter().fold(0, |seen, &[u, v]| {
            if is_unit(u) && is_unit(v) {
                seen | 1 << (u.round() as u8 * 2 + v.round() as u8)
            } else {
                seen
            }
        }) == 0b1111
    };
    let plane = [1, 1, 2, 2, 0, 0][facing as usize];
    let side = (facing as u8 & 1) as f32;
    let positions = face.quad.positions;
    face.quad.facing == facing
        && positions.iter().all(|p| (p[plane] - side).abs() < EPSILON)
        && corners(positions.map(|p| standard_uv(facing, p)))
        && corners(face.quad.uv)
}



fn is_full_cube_face(face: &BakedFace, facing: ModelDirection) -> bool {
    if face.quad.facing != facing {
        return false;
    }
    let mut corners_seen = 0;
    for (&position, &uv) in face.quad.positions.iter().zip(&face.quad.uv) {
        match check_vertex(position, uv, facing) {
            Some(corner) => corners_seen |= corner,
            None => return false,
        }
    }
    corners_seen == 0b1111
}



pub(super) fn check_vertex(
    position: [f32; 3],
    [u, v]: [f32; 2],
    face: ModelDirection,
) -> Option<u8> {
    if !position.iter().all(|&c| is_unit(c)) {
        return None;
    }
    let along_normal = position[[1, 1, 2, 2, 0, 0][face as usize]];
    let expected_plane = (face as u8 & 1) as f32;
    if (along_normal - expected_plane).abs() > EPSILON {
        return None;
    }
    let [local_u, local_v] = standard_uv(face, position);
    let tolerance = 0.01 + EPSILON;
    if (u - local_u).abs() > tolerance || (v - local_v).abs() > tolerance {
        return None;
    }
    Some(1 << (local_u.round() as u8 * 2 + local_v.round() as u8))
}



fn is_unit(value: f32) -> bool {
    value.abs() < EPSILON || (value - 1.0).abs() < EPSILON
}
