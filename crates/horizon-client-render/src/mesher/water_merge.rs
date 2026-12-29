use super::{FLUID_BIT, TerrainVertex};
use crate::gfx::translucency::quads_are_coplanar_horizontal;

const ORDERS: [[[u16; 2]; 4]; 2] = [
    [[0, 0], [0, 1], [1, 1], [1, 0]],
    [[0, 0], [1, 0], [1, 1], [0, 1]],
];
const EMPTY: u32 = u32::MAX;

pub(super) fn is_merged(quad: &[TerrainVertex; 4]) -> bool {
    [0, 2].map(|axis| (quad[2].pos[axis] - quad[0].pos[axis]).abs() > 1.0) != [false; 2]
}

fn look(quad: &[TerrainVertex; 4]) -> (u16, u16, u32) {
    (quad[0].layer, quad[0].light, quad[0].color)
}

fn still_side(quad: &[TerrainVertex; 4]) -> Option<usize> {
    let [x, _, z] = quad[0].pos;
    ORDERS.iter().position(|order| {
        quad.iter().zip(order).all(|(v, &[dx, dz])| {
            v.pos[0] == x + f32::from(dx)
                && v.pos[2] == z + f32::from(dz)
                && v.uv == [dx << 15, dz << 15]
                && (v.layer, v.light, v.color) == look(quad)
        })
    })
}

pub(super) fn merge(vertices: &[TerrainVertex], out: &mut Vec<TerrainVertex>) -> bool {
    out.clear();
    let quads = vertices.as_chunks::<4>().0;
    if quads.len() < 2
        || quads.iter().any(|quad| quad[0].color & FLUID_BIT != 0)
        || !quads_are_coplanar_horizontal(quads, &|v: &TerrainVertex| v.pos)
    {
        return false;
    }
    let mut sides = [[EMPTY; 256]; 2];
    for (i, quad) in quads.iter().enumerate() {
        let Some(side) = still_side(quad) else {
            out.extend_from_slice(quad);
            continue;
        };
        let cell = quad[0].pos[2] as usize * 16 + quad[0].pos[0] as usize;
        if std::mem::replace(&mut sides[side][cell], i as u32) != EMPTY {
            return false;
        }
    }
    for (cells, order) in sides.iter_mut().zip(ORDERS) {
        for start in 0..256 {
            if cells[start] == EMPTY {
                continue;
            }
            let mut quad = quads[cells[start] as usize];
            let (x, z) = (start % 16, start / 16);
            let same = |cell: usize| {
                cells[cell] != EMPTY && look(&quads[cells[cell] as usize]) == look(&quad)
            };
            let width = (x..16).take_while(|&x| same(16 * z + x)).count();
            let depth = (z..16)
                .take_while(|&z| (x..x + width).all(|x| same(16 * z + x)))
                .count();
            for z in z..z + depth {
                cells[16 * z + x..16 * z + x + width].fill(EMPTY);
            }
            if width * depth > 1 {
                for (v, [dx, dz]) in quad.iter_mut().zip(order) {
                    let [w, d] = [dx * width as u16, dz * depth as u16];
                    v.pos[0] = (x as u16 + w) as f32;
                    v.pos[2] = (z as u16 + d) as f32;
                    v.uv = [32 * w, 32 * d];
                }
            }
            out.extend_from_slice(&quad);
        }
    }
    out.len() < vertices.len()
}
