// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/GreedyMesher.java

use super::quad_facing::QuadFacing;
use super::vertex_codec::{MAX_REPEAT, TerrainQuad, TerrainVertex, largest_repeat};
use horizon_core::jmath::round_f32;
use indexmap::IndexMap;



const CHANNELS: usize = 5;
const EPS: f32 = 1.0e-4;



#[derive(PartialEq, Eq, Hash)]
struct Key {
    facing: QuadFacing,
    plane: i32,
    cutoff: u32,
    mip: bool,
    uv: [i32; 4],
    orient: u32,
    layer: u16,
    emission: u8,
}



struct Cell<'a> {
    a: i32,
    b: i32,
    quad: &'a TerrainQuad,
    corners: [[i32; CHANNELS]; 4],
    vertex_at: [u8; 4],
}



pub fn merge(quads: Vec<TerrainQuad>) -> Vec<TerrainQuad> {
    let mut groups: IndexMap<Key, Vec<Cell>> = IndexMap::new();
    let mut out = Vec::with_capacity(quads.len());
    for q in &quads {
        let Some((cell, plane, orient)) = eligible_cell(q) else {
            out.push(*q);
            continue;
        };
        let uv = |i: usize, pick: fn(f32, f32) -> f32| {
            round_f32(
                q.vertices
                    .iter()
                    .map(|v| v.uv[i])
                    .reduce(pick)
                    .unwrap_or(0.0)
                    * 32768.0,
            )
        };
        let key = Key {
            facing: q.facing,
            plane,
            cutoff: q.alpha_cutoff_index,
            mip: q.mip,
            uv: [
                uv(0, f32::min),
                uv(1, f32::min),
                uv(0, f32::max),
                uv(1, f32::max),
            ],
            orient,
            layer: q.layer,
            emission: q.emission,
        };
        groups.entry(key).or_default().push(cell);
    }
    if groups.is_empty() {
        return quads;
    }
    for (key, group) in &mut groups {
        merge_group(key.orient, group, &mut out);
    }
    out
}



fn merge_group(orient: u32, group: &mut [Cell], out: &mut Vec<TerrainQuad>) {
    if let [only] = group {
        out.push(*only.quad);
        return;
    }
    group.sort_by_key(|c| (c.b, c.a));
    let grid: &[Cell] = group;
    let find = |a: i32, b: i32| {
        let i = grid
            .partition_point(|c| (c.b, c.a) <= (b, a))
            .checked_sub(1)?;
        ((grid[i].a, grid[i].b) == (a, b)).then_some(i)
    };
    let mut used = vec![false; grid.len()];
    for c in grid {
        let here = find(c.a, c.b).unwrap_or(0);
        if used[here] {
            continue;
        }
        let free_cell = |a: i32, b: i32| find(a, b).filter(|&i| !used[i]).map(|i| &grid[i]);
        let max_run = MAX_REPEAT as i32;
        let (mut width, mut height) = (1, 1);
        if let Some(plane) = Plane::begin(c) {
            while width < max_run
                && free_cell(c.a + width, c.b).is_some_and(|next| plane.fits(next, width, 0))
            {
                width += 1;
            }
            width = largest_repeat(width as u32) as i32;
            while height < max_run
                && (0..width).all(|i| {
                    free_cell(c.a + i, c.b + height).is_some_and(|next| plane.fits(next, i, height))
                })
            {
                height += 1;
            }
            height = largest_repeat(height as u32) as i32;
        }
        for j in 0..height {
            for i in 0..width {
                if let Some(cell) = find(c.a + i, c.b + j) {
                    used[cell] = true;
                }
            }
        }
        out.push(if width == 1 && height == 1 {
            *c.quad
        } else {
            let corner = |high_a: bool, high_b: bool| {
                let a = c.a + if high_a { width - 1 } else { 0 };
                let b = c.b + if high_b { height - 1 } else { 0 };
                let cell = &grid[find(a, b).unwrap_or(here)];
                let slot = usize::from(high_a) * 2 + usize::from(high_b);
                cell.quad.vertices[usize::from(cell.vertex_at[slot])]
            };
            expand(c, orient, width, height, corner)
        });
    }
}



struct Plane {
    v00: [i32; CHANNELS],
    du: [i32; CHANNELS],
    dv: [i32; CHANNELS],
}



impl Plane {
    fn begin(seed: &Cell) -> Option<Self> {
        let [p00, p01, p10, p11] = seed.corners;
        let plane = Self {
            v00: p00,
            du: std::array::from_fn(|ch| p10[ch] - p00[ch]),
            dv: std::array::from_fn(|ch| p01[ch] - p00[ch]),
        };
        (0..CHANNELS)
            .all(|ch| p11[ch] == p00[ch] + plane.du[ch] + plane.dv[ch])
            .then_some(plane)
    }



    fn fits(&self, cell: &Cell, ci: i32, cj: i32) -> bool {
        cell.corners.iter().zip(0..).all(|(corner, slot)| {
            let i = ci + (slot >> 1);
            let j = cj + (slot & 1);
            (0..CHANNELS).all(|ch| corner[ch] == self.v00[ch] + i * self.du[ch] + j * self.dv[ch])
        })
    }
}



fn expand(
    c: &Cell,
    orient: u32,
    width: i32,
    height: i32,
    corner_vertex: impl Fn(bool, bool) -> TerrainVertex,
) -> TerrainQuad {
    let (_, axis_a, axis_b) = plane_axes(c.quad.facing).unwrap_or((0, 1, 2));
    let mut quad = *c.quad;
    for v in &mut quad.vertices {
        let high_a = round_f32(v.pos[axis_a]) > c.a;
        let high_b = round_f32(v.pos[axis_b]) > c.b;
        let shade = corner_vertex(high_a, high_b);
        v.color_abgr = shade.color_abgr;
        v.block_light = shade.block_light;
        v.sky_light = shade.sky_light;
        v.pos[axis_a] = (if high_a { c.a + width } else { c.a }) as f32;
        v.pos[axis_b] = (if high_b { c.b + height } else { c.b }) as f32;
    }
    let u_along_b = orient & 1 != 0;
    quad.repeat_u = if u_along_b { height } else { width } as u32;
    quad.repeat_v = if u_along_b { width } else { height } as u32;
    quad
}



fn eligible_cell(q: &TerrainQuad) -> Option<(Cell<'_>, i32, u32)> {
    if q.translucent {
        return None;
    }
    let (axis, axis_a, axis_b) = plane_axes(q.facing)?;
    let plane = q.vertices[0].pos[axis];
    let mut min = [f32::MAX; 2];
    let mut max = [-f32::MAX; 2];
    for v in &q.vertices {
        if !near(v.pos[axis], plane) {
            return None;
        }
        for (i, along) in [axis_a, axis_b].into_iter().enumerate() {
            min[i] = min[i].min(v.pos[along]);
            max[i] = max[i].max(v.pos[along]);
        }
    }
    if !unit_span(min[0], max[0]) || !unit_span(min[1], max[1]) || !integral(plane) {
        return None;
    }
    let orient = uv_orientation(q, axis_a, axis_b)?;
    let [a, b] = min.map(round_f32);
    let mut corners = [[0; CHANNELS]; 4];
    let mut vertex_at = [u8::MAX; 4];
    for (v, i) in q.vertices.iter().zip(0..) {
        let da = round_f32(v.pos[axis_a]) > a;
        let db = round_f32(v.pos[axis_b]) > b;
        let slot = usize::from(da) * 2 + usize::from(db);
        if vertex_at[slot] != u8::MAX {
            return None;
        }
        vertex_at[slot] = i;
        let color = v.color_abgr;
        corners[slot] = [
            color & 0xFF,
            (color >> 8) & 0xFF,
            (color >> 16) & 0xFF,
            v.block_light,
            v.sky_light,
        ]
        .map(u32::cast_signed);
    }
    let cell = Cell {
        a,
        b,
        quad: q,
        corners,
        vertex_at,
    };
    Some((cell, round_f32(plane), orient))
}



fn uv_orientation(q: &TerrainQuad, axis_a: usize, axis_b: usize) -> Option<u32> {
    let origin = &q.vertices[0];
    let (a0, b0) = (origin.pos[axis_a], origin.pos[axis_b]);
    let mut along_a = None;
    let mut along_b = None;
    for o in &q.vertices[1..] {
        match (near(o.pos[axis_a], a0), near(o.pos[axis_b], b0)) {
            (false, true) => along_a = Some(o),
            (true, false) => along_b = Some(o),
            _ => {}
        }
    }
    let (along_a, along_b) = (along_a?, along_b?);
    let sign_a = if along_a.pos[axis_a] > a0 { 1.0 } else { -1.0 };
    let sign_b = if along_b.pos[axis_b] > b0 { 1.0 } else { -1.0 };
    let [du_a, dv_a] = [0, 1].map(|i| (along_a.uv[i] - origin.uv[i]) * sign_a);
    let [du_b, dv_b] = [0, 1].map(|i| (along_b.uv[i] - origin.uv[i]) * sign_b);
    let u_along_b = f32::abs(du_b) > f32::abs(du_a);
    let (du, dv) = if u_along_b {
        (du_b, dv_a)
    } else {
        (du_a, dv_b)
    };
    (du != 0.0 && dv != 0.0)
        .then(|| u32::from(u_along_b) | u32::from(du < 0.0) << 1 | u32::from(dv < 0.0) << 2)
}



fn plane_axes(facing: QuadFacing) -> Option<(usize, usize, usize)> {
    match facing {
        QuadFacing::PosX | QuadFacing::NegX => Some((0, 1, 2)),
        QuadFacing::PosY | QuadFacing::NegY => Some((1, 0, 2)),
        QuadFacing::PosZ | QuadFacing::NegZ => Some((2, 0, 1)),
        QuadFacing::Unassigned => None,
    }
}



fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= EPS
}



fn integral(f: f32) -> bool {
    (f - round_f32(f) as f32).abs() <= EPS
}



fn unit_span(min: f32, max: f32) -> bool {
    integral(min) && ((max - min) - 1.0).abs() <= EPS
}



#[cfg(test)]
mod tests {
    use super::*;



    fn face(x: f32, z: f32, block_light: [u32; 4]) -> TerrainQuad {
        let v = |dx: f32, dz: f32, light: u32| TerrainVertex {
            pos: [x + dx, 4.0, z + dz],
            uv: [dx, dz],
            color_abgr: 0xFFFF_FFFF,
            block_light: light,
            sky_light: 248,
        };
        TerrainQuad {
            facing: QuadFacing::PosY,
            translucent: false,
            alpha_cutoff_index: 0,
            mip: true,
            vertices: [
                v(0.0, 0.0, block_light[0]),
                v(0.0, 1.0, block_light[1]),
                v(1.0, 1.0, block_light[2]),
                v(1.0, 0.0, block_light[3]),
            ],
            repeat_u: 1,
            repeat_v: 1,
            tiled: false,
            layer: 7,
            emission: 0,
        }
    }



    #[test]
    fn runs_round_down_to_powers_of_two() {
        let quads = (0..21).map(|i| face((i % 7) as f32, (i / 7) as f32, [40; 4]));
        let merged = merge(quads.collect());
        let mut sizes: Vec<_> = merged.iter().map(|q| (q.repeat_u, q.repeat_v)).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, [(1, 1), (1, 2), (2, 1), (2, 2), (4, 1), (4, 2)]);
        let big = merged
            .iter()
            .find(|q| q.repeat_u * q.repeat_v == 8)
            .unwrap();
        assert_eq!(big.vertices[2].pos, [4.0, 4.0, 2.0]);
        assert_eq!(big.vertices[2].uv, [1.0, 1.0]);
    }



    #[test]
    fn a_light_ramp_merges_only_while_affine() {
        let ramp = |i: u32| face(i as f32, 0.0, [i * 8, i * 8, i * 8 + 8, i * 8 + 8]);
        let merged = merge((0..4).map(ramp).collect());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].vertices.map(|v| v.block_light), [0, 0, 32, 32]);
        let mut broken: Vec<_> = (0..4).map(ramp).collect();
        broken[2] = face(2.0, 0.0, [16, 16, 25, 25]);
        assert_eq!(merge(broken).len(), 3);
    }



    #[test]
    fn unlike_faces_stay_apart() {
        let mut other_layer = face(1.0, 0.0, [40; 4]);
        other_layer.layer = 8;
        let mut half = face(2.0, 0.0, [40; 4]);
        half.vertices[2].pos[0] = 2.5;
        half.vertices[3].pos[0] = 2.5;
        let quads = vec![face(0.0, 0.0, [40; 4]), other_layer, half];
        assert_eq!(merge(quads).len(), 3);
    }
}
