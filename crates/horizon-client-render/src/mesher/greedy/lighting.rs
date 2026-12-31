// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/client/GreedyLighting.java (isUniformQuad, computeSubQuadLightingAndTint and their helpers)
use super::super::{Info, MeshTables, Padded, Tints, lighting, packed};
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
}



#[derive(Clone, Copy, Default)]
pub(super) struct TileLighting {
    pub brightness: [f32; 4],
    pub gray: [u32; 4],
    pub lightmap: [u32; 4],
}



#[derive(Clone, Copy, Default)]
pub(super) struct SubQuadLighting {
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
            brightness: [surface.shade.by; 4],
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
        brightness: std::array::from_fn(|i| lit.brightness[vertex(i)] * surface.shade.by),
        gray: std::array::from_fn(|i| lit.gray[vertex(i)] as u32),
        lightmap: std::array::from_fn(|i| lit.coords[vertex(i)]),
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
            tile(&[i]);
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
