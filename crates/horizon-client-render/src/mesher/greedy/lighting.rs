// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/client/GreedyLighting.java (isUniformQuad, computeSubQuadLightingAndTint,
// computeSingleCornerLighting, AO_CORNER_FOR_VERTEX, tintColorForTile, sampleFaceLight, latticeFaceLightMatches)
// Not translated: computeTileLighting, fillFlatLighting and blend. compute_tile_lighting calls Horizon's own
// ambient occlusion instead, and compute_single_corner_lighting uses its samples, shades and light blend, so
// that a merged corner has the same light as the corner of an unmerged face.
use super::super::lighting::AoTable;
use super::super::{Info, MeshTables, Padded, Tints, lighting, packed};
use super::face_layer_cache::FaceAppearance;
use super::greedy_mesher::GreedyQuad;
use crate::models::catalog::QuadShape;
use horizon_assets::model::Direction as ModelDirection;



pub(super) struct Surface<'a> {
    pub tables: &'a MeshTables,
    pub pad: &'a Padded,
    pub shape: &'a QuadShape,
    pub shade: &'static lighting::Shade,
    pub info: &'a Info,
    pub id: u32,
    pub face: ModelDirection,
    pub smooth: bool,
    pub nether: bool,
    pub aggressive: bool,
    pub looks: bool,
    pub layers: &'a [FaceAppearance],
}



#[derive(Clone, Copy, Default)]
pub(super) struct TileLighting {
    pub brightness: [f32; 4],
    pub gray: [u32; 4],
    pub lightmap: [u32; 4],
}



#[derive(Clone, Copy, Default)]
pub(super) struct SubQuadLighting {
    pub brightness: [f32; 4],
    pub gray: [u32; 4],
    pub lightmap: [u32; 4],
    pub tint: [u32; 4],
}



pub(super) fn tile_position(face: ModelDirection, q: [i32; 3], u: i32, v: i32) -> [i32; 3] {
    use ModelDirection::{Down, East, North, South, Up, West};
    match face {
        North | South => [q[0] + u, q[1] + v, q[2]],
        West | East => [q[0], q[1] + v, q[2] + u],
        Down | Up => [q[0] + u, q[1], q[2] + v],
    }
}



pub(super) fn compute_tile_lighting(surface: &Surface, pos: [i32; 3]) -> TileLighting {
    if !surface.smooth {
        let light = lighting::coords(surface.pad, surface.info, lighting::step(pos, surface.face));
        return TileLighting {
            brightness: [1.0; 4],
            gray: [surface.shade.gray as u32; 4],
            lightmap: [light; 4],
        };
    }
    let lit = match surface.tables.ao_info.get(surface.id as usize) {
        Some(&own) => lighting::ambient_occlusion(
            surface.pad,
            &surface.tables.ao_info,
            own,
            pos,
            surface.shape,
            surface.face,
            surface.info.full,
            surface.shade,
        ),
        None => lighting::ambient_occlusion_full(
            surface.pad,
            &surface.tables.info,
            surface.info,
            pos,
            surface.shape,
            surface.face,
            surface.shade,
        ),
    };
    let vertex = |i: usize| (i + 1) & 3;
    TileLighting {
        brightness: std::array::from_fn(|i| lit.brightness[vertex(i)]),
        gray: std::array::from_fn(|i| lit.gray[vertex(i)] as u32),
        lightmap: std::array::from_fn(|i| lit.coords[vertex(i)]),
    }
}



#[derive(Clone, Copy)]
pub(super) struct CornerLighting {
    pub brightness: f32,
    pub gray: u32,
    pub lightmap: u32,
}



const AO_CORNER_FOR_VERTEX: [[usize; 4]; 6] = [
    [1, 2, 3, 0],
    [3, 0, 1, 2],
    [2, 3, 0, 1],
    [1, 2, 3, 0],
    [2, 3, 0, 1],
    [0, 1, 2, 3],
];



fn compute_single_corner_lighting(
    surface: &Surface,
    pos: [i32; 3],
    vertex_index: usize,
) -> CornerLighting {
    let Surface {
        tables,
        pad,
        shade,
        face,
        ..
    } = *surface;
    if !surface.smooth {
        return CornerLighting {
            brightness: 1.0,
            gray: shade.gray as u32,
            lightmap: lighting::coords(pad, surface.info, lighting::step(pos, face)),
        };
    }
    if tables.ao_info.is_empty() {
        sample_single_corner(pad, &tables.info, pos, face, shade, vertex_index)
    } else {
        sample_single_corner(pad, &tables.ao_info[..], pos, face, shade, vertex_index)
    }
}



pub(super) fn sample_single_corner<T: AoTable>(
    pad: &Padded,
    table: T,
    pos: [i32; 3],
    face: ModelDirection,
    shade: &lighting::Shade,
    vertex_index: usize,
) -> CornerLighting {
    let samples = &lighting::SAMPLES[face as usize];
    let ao_idx = AO_CORNER_FOR_VERTEX[face as usize][vertex_index];
    let side_a = if ao_idx == 0 || ao_idx == 1 { 0 } else { 1 };
    let side_b = if ao_idx == 0 || ao_idx == 3 { 3 } else { 2 };

    let face_at = super::super::pi(pos[0], pos[1], pos[2]) as isize + samples.step;
    let sample = |offset: isize| {
        let i = (face_at + offset) as usize;
        let state = table.state_at(pad, i);
        (T::coords(state, pad.light[i]), state)
    };
    let is_open_at = |side: usize| {
        T::permeable(table.state_at(pad, (face_at + samples.out[side]) as usize))
    };

    let (light_a, shade_a) = sample(samples.corners[side_a]);
    let (light_b, shade_b) = sample(samples.corners[side_b]);
    let (light_d, shade_d) = if is_open_at(side_a) || is_open_at(side_b) {
        sample(samples.diagonal[side_a][side_b])
    } else if side_a == 0 {
        (light_a, shade_a)
    } else {
        sample(samples.corners[0])
    };
    let (light_f, shade_f) = sample(0);

    let ao = T::corner([shade_b, shade_a, shade_d, shade_f]);
    let [light_b, light_a, light_d] = lighting::lift_dark([light_b, light_a, light_d], light_f);
    CornerLighting {
        brightness: T::brightness(ao),
        gray: T::gray(ao, shade) as u32,
        lightmap: lighting::blend(light_b, light_a, light_d, light_f),
    }
}



pub(super) fn tint_color_for_tile(
    surface: &Surface,
    tints: &mut Tints,
    pos: [i32; 3],
    tint_index: i32,
) -> u32 {
    if tint_index < 0 {
        return packed::WHITE;
    }
    surface
        .tables
        .tint_at(
            (surface.id, surface.info),
            tint_index,
            tints,
            pos,
            surface.nether,
            false,
        )
        .unwrap_or(packed::WHITE)
}



pub(super) fn compute_sub_quad_lighting_and_tint(
    surface: &Surface,
    tints: &mut Tints,
    sub_w: i32,
    sub_h: i32,
    cb: [[i32; 3]; 4],
    tint_index: i32,
) -> SubQuadLighting {
    let mut out = SubQuadLighting::default();
    let mut tile = |corners: &[usize]| {
        let pos = cb[corners[0]];
        let lighting = compute_tile_lighting(surface, pos);
        let tint = tint_color_for_tile(surface, tints, pos, tint_index);
        for &i in corners {
            out.brightness[i] = lighting.brightness[i];
            out.gray[i] = lighting.gray[i];
            out.lightmap[i] = lighting.lightmap[i];
            out.tint[i] = tint;
        }
    };
    if sub_w == 1 && sub_h == 1 {
        tile(&[0, 1, 2, 3]);
    } else if sub_h == 1 {
        tile(&[0, 3]);
        tile(&[1, 2]);
    } else if sub_w == 1 {
        tile(&[0, 1]);
        tile(&[2, 3]);
    } else {
        for i in 0..4 {
            let corner = compute_single_corner_lighting(surface, cb[i], i);
            out.brightness[i] = corner.brightness;
            out.gray[i] = corner.gray;
            out.lightmap[i] = corner.lightmap;
            out.tint[i] = tint_color_for_tile(surface, tints, cb[i], tint_index);
        }
    }
    out
}



pub(super) fn is_uniform_quad(
    surface: &Surface,
    tints: &mut Tints,
    quad: &GreedyQuad,
    light_step: i32,
    tint_index: i32,
) -> bool {
    let (w, h) = (i32::from(quad.width), i32::from(quad.height));
    if w <= light_step && h <= light_step {
        return true;
    }
    let q = [quad.x, quad.y, quad.z].map(i32::from);

    if surface.aggressive {
        let ref_face_light = sample_face_light(surface, q);
        if !lattice_face_light_matches(surface, q, w, h, light_step, ref_face_light) {
            return false;
        }
    }

    let reference = compute_tile_lighting(surface, q);
    let ref_br = reference.brightness[0];
    let ref_lm = reference.lightmap[0];
    if !corners_match(&reference, ref_br, ref_lm) {
        return false;
    }
    let ref_tint = tint_color_for_tile(surface, tints, q, tint_index);

    let mut check_uniform_row = |tv: i32| {
        let mut tile_matches_uniform = |tu: i32| {
            if tu == 0 && tv == 0 {
                return true;
            }
            let pos = tile_position(surface.face, q, tu, tv);
            if tint_index >= 0 && tint_color_for_tile(surface, tints, pos, tint_index) != ref_tint {
                return false;
            }
            corners_match(&compute_tile_lighting(surface, pos), ref_br, ref_lm)
        };
        (0..w)
            .step_by(light_step as usize)
            .all(&mut tile_matches_uniform)
            && ((w - 1) % light_step == 0 || tile_matches_uniform(w - 1))
    };
    (0..h)
        .step_by(light_step as usize)
        .all(&mut check_uniform_row)
        && ((h - 1) % light_step == 0 || check_uniform_row(h - 1))
}



fn corners_match(tile: &TileLighting, ref_br: f32, ref_lm: u32) -> bool {
    (0..4).all(|i| tile.lightmap[i] == ref_lm && (tile.brightness[i] - ref_br).abs() <= 1.0e-4)
}



fn sample_face_light(surface: &Surface, pos: [i32; 3]) -> u32 {
    let [x, y, z] = lighting::step(pos, surface.face);
    let i = super::super::pi(x, y, z);
    let state = &surface.tables.info[surface.pad.blocks[i] as usize];
    lighting::coords_at(surface.pad, state, i)
}



fn lattice_face_light_matches(
    surface: &Surface,
    q: [i32; 3],
    w: i32,
    h: i32,
    light_step: i32,
    ref_light: u32,
) -> bool {
    let face_light_at = |tu: i32, tv: i32| {
        sample_face_light(surface, tile_position(surface.face, q, tu, tv)) == ref_light
    };
    if !face_light_at(w - 1, 0) || !face_light_at(0, h - 1) || !face_light_at(w - 1, h - 1) {
        return false;
    }
    let row = |tv: i32| {
        (0..w)
            .step_by(light_step as usize)
            .all(|tu| face_light_at(tu, tv))
            && ((w - 1) % light_step == 0 || face_light_at(w - 1, tv))
    };
    (0..h).step_by(light_step as usize).all(row) && ((h - 1) % light_step == 0 || row(h - 1))
}
