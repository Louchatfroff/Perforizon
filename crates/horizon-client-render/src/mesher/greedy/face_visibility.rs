// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/client/GreedyFaceVisibility.java
use super::super::{DIRECTIONS, MeshTables, OFFSETS, Padded, lighting, pi, step_index};
use super::greedy_mesher::{FaceMask, SECTION_SIZE, index};
use horizon_world::{block_render::FaceVisibility, registry::BlockStateId};



static AO_OFFSETS: [[isize; 8]; 6] = {
    let mut offsets = [[0; 8]; 6];
    let mut face = 0;
    while face < 6 {
        let (ax1, ax2) = match face {
            0 | 1 => ([1, 0, 0], [0, 0, 1]),
            2 | 3 => ([1, 0, 0], [0, 1, 0]),
            _ => ([0, 0, 1], [0, 1, 0]),
        };
        let step = OFFSETS[face];
        let mut idx = 0;
        let mut cell = 0;
        while cell < 9 {
            let (a, b) = (cell / 3 - 1, cell % 3 - 1);
            if a != 0 || b != 0 {
                offsets[face][idx] = step + a * step_index(ax1) + b * step_index(ax2);
                idx += 1;
            }
            cell += 1;
        }
        face += 1;
    }
    offsets
};



pub(super) fn populate(
    tables: &MeshTables,
    visibility: &mut FaceVisibility,
    pad: &Padded,
    section_states: &[u32],
    visible_faces: &mut [FaceMask; 6],
    face_merge_keys: &mut [Vec<u32>; 6],
    eligible_indices: &[u16],
    aggressive: bool,
) {
    *visible_faces = [FaceMask::EMPTY; 6];
    for &idx in eligible_indices {
        let idx = usize::from(idx);
        let state = section_states[idx];
        let (x, y, z) = (idx & 15, idx >> 8 & 15, idx >> 4 & 15);
        let cell = pi(x as i32, y as i32, z as i32);
        for (face, (direction, step, opposite)) in DIRECTIONS.into_iter().enumerate() {
            let [nx, ny, nz] = [
                x.wrapping_add_signed(step[0] as isize),
                y.wrapping_add_signed(step[1] as isize),
                z.wrapping_add_signed(step[2] as isize),
            ];
            if nx < SECTION_SIZE
                && ny < SECTION_SIZE
                && nz < SECTION_SIZE
                && section_states[index(nx, ny, nz)] != 0
            {
                continue;
            }
            let neighbor = pad.blocks[cell.wrapping_add_signed(OFFSETS[face])];
            let shown = neighbor == 0
                || tables.full_faces[neighbor as usize] >> opposite & 1 == 0
                    && visibility
                        .should_render_face(
                            BlockStateId(state),
                            BlockStateId(neighbor),
                            direction,
                            true,
                        )
                        .unwrap_or(true);
            if shown {
                visible_faces[face].set(idx);
                face_merge_keys[face][idx] = if aggressive {
                    0
                } else {
                    compute_ao_key(tables, pad, cell, face)
                };
            }
        }
    }
}



pub(super) fn compute_ao_key(tables: &MeshTables, pad: &Padded, cell: usize, face: usize) -> u32 {
    let mut key = 0;
    for (i, &offset) in AO_OFFSETS[face].iter().enumerate() {
        if occludes(tables, pad.blocks[cell.wrapping_add_signed(offset)]) {
            key |= 1 << i;
        }
    }
    let front = cell.wrapping_add_signed(OFFSETS[face]);
    let packed_light = lighting::coords_at(pad, &tables.info[pad.blocks[front] as usize], front);
    key |= (packed_light >> 4 & 0xF) << 8;
    key |= (packed_light >> 20 & 0xF) << 12;
    key
}



fn occludes(tables: &MeshTables, id: u32) -> bool {
    match tables.ao_info.get(id as usize) {
        Some(info) => !info.permeable(),
        None => !tables.info[id as usize].permeable,
    }
}
