// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/main/java/hi/sierra/greedy_meshing/GreedyMesher.java



pub(crate) const SECTION_SIZE: usize = 16;
const TOTAL_BLOCKS: usize = SECTION_SIZE * SECTION_SIZE * SECTION_SIZE;



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GreedyQuad {
    pub face: u8,
    pub x: u8,
    pub y: u8,
    pub z: u8,
    pub width: u8,
    pub height: u8,
    pub state: u32,
}



pub(crate) const fn index(x: usize, y: usize, z: usize) -> usize {
    y << 8 | z << 4 | x
}



const fn sweep_index(face: usize, depth: usize, row: usize, col: usize) -> usize {
    match face {
        0 | 1 => index(col, depth, row),
        2 | 3 => index(col, row, depth),
        _ => index(depth, row, col),
    }
}



static SWEEP_TO_BLOCK: [[[u16; SECTION_SIZE * SECTION_SIZE]; SECTION_SIZE]; 6] = {
    let mut table = [[[0; SECTION_SIZE * SECTION_SIZE]; SECTION_SIZE]; 6];
    let mut face = 0;
    while face < 6 {
        let mut i = 0;
        while i < TOTAL_BLOCKS {
            table[face][i >> 8][i & 255] = sweep_index(face, i >> 8, i >> 4 & 15, i & 15) as u16;
            i += 1;
        }
        face += 1;
    }
    table
};



static BLOCK_TO_SWEEP: [[u16; TOTAL_BLOCKS]; 6] = {
    let mut table = [[0; TOTAL_BLOCKS]; 6];
    let mut face = 0;
    while face < 6 {
        let mut i = 0;
        while i < TOTAL_BLOCKS {
            table[face][sweep_index(face, i >> 8, i >> 4 & 15, i & 15)] = i as u16;
            i += 1;
        }
        face += 1;
    }
    table
};



#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FaceMask([u64; TOTAL_BLOCKS / 64]);



impl FaceMask {
    pub const EMPTY: Self = Self([0; TOTAL_BLOCKS / 64]);

    pub fn set(&mut self, i: usize) {
        self.0[i >> 6] |= 1 << (i & 63);
    }

    pub fn get(&self, i: usize) -> bool {
        self.0[i >> 6] >> (i & 63) & 1 != 0
    }

    pub fn is_empty(&self) -> bool {
        self.0 == Self::EMPTY.0
    }
}



const CAP: usize = 256;
const HASH_BITS: u32 = 9;
const HASH_SIZE: usize = 1 << HASH_BITS;
const HASH_MASK: usize = HASH_SIZE - 1;



pub(crate) struct BinarySweepState {
    rows: [u32; CAP * SECTION_SIZE],
    keys: [u64; CAP],
    depth_cells: [u16; TOTAL_BLOCKS],
    depth_counts: [usize; SECTION_SIZE],
    hash_stamp: [u32; HASH_SIZE],
    hash_key: [u64; HASH_SIZE],
    hash_val: [u16; HASH_SIZE],
    stamp: u32,
}



impl Default for BinarySweepState {
    fn default() -> Self {
        Self {
            rows: [0; CAP * SECTION_SIZE],
            keys: [0; CAP],
            depth_cells: [0; TOTAL_BLOCKS],
            depth_counts: [0; SECTION_SIZE],
            hash_stamp: [0; HASH_SIZE],
            hash_key: [0; HASH_SIZE],
            hash_val: [0; HASH_SIZE],
            stamp: 0,
        }
    }
}



impl BinarySweepState {
    fn next_stamp(&mut self) -> u32 {
        self.stamp += 1;
        if self.stamp == u32::MAX {
            self.hash_stamp.fill(0);
            self.stamp = 1;
        }
        self.stamp
    }
}



pub(crate) fn binary_keyed_sweep(
    blocks: &[u32],
    face_masks: &[FaceMask; 6],
    merge_keys: &[Vec<u32>; 6],
    bw: &mut BinarySweepState,
    out: &mut Vec<GreedyQuad>,
) {
    out.clear();
    for face in 0..6 {
        let visible = &face_masks[face];
        if visible.is_empty() {
            continue;
        }
        let face_keys = &merge_keys[face][..TOTAL_BLOCKS];
        let table = &SWEEP_TO_BLOCK[face];
        let inverse = &BLOCK_TO_SWEEP[face];

        bw.depth_counts.fill(0);
        for (word, &bits) in visible.0.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let bi = word << 6 | bits.trailing_zeros() as usize;
                bits &= bits - 1;
                if blocks[bi] == 0 {
                    continue;
                }
                let depth = usize::from(inverse[bi] >> 8);
                bw.depth_cells[(depth << 8) + bw.depth_counts[depth]] = bi as u16;
                bw.depth_counts[depth] += 1;
            }
        }

        for depth in 0..SECTION_SIZE {
            let cell_count = bw.depth_counts[depth];
            if cell_count == 0 {
                continue;
            }
            let lookup = &table[depth];
            let cell_base = depth << 8;
            let mut n_groups = 0;
            let mut last_gid = None;
            let stamp = bw.next_stamp();

            for c in 0..cell_count {
                let bi = usize::from(bw.depth_cells[cell_base + c]);
                let packed = usize::from(inverse[bi]);
                let row = packed >> 4 & 0xF;
                let col = packed & 0xF;

                let ck = u64::from(blocks[bi]) << 32 | u64::from(face_keys[bi]);
                let mut slot = 0;
                let mut found = last_gid.filter(|&gid: &usize| bw.keys[gid] == ck);
                if found.is_none() {
                    slot = (ck.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - HASH_BITS)) as usize;
                    while bw.hash_stamp[slot] == stamp {
                        if bw.hash_key[slot] == ck {
                            found = Some(usize::from(bw.hash_val[slot]));
                            break;
                        }
                        slot = (slot + 1) & HASH_MASK;
                    }
                }
                let gid = match found {
                    Some(gid) => gid,
                    None => {
                        let gid = n_groups;
                        n_groups += 1;
                        bw.keys[gid] = ck;
                        bw.hash_stamp[slot] = stamp;
                        bw.hash_key[slot] = ck;
                        bw.hash_val[slot] = gid as u16;
                        bw.rows[gid * SECTION_SIZE..][..SECTION_SIZE].fill(0);
                        gid
                    }
                };
                last_gid = Some(gid);
                bw.rows[gid * SECTION_SIZE + row] |= 1 << col;
            }

            for g in 0..n_groups {
                let state = (bw.keys[g] >> 32) as u32;
                let rows = &mut bw.rows[g * SECTION_SIZE..][..SECTION_SIZE];
                for row in 0..SECTION_SIZE {
                    let mut bits = rows[row];
                    while bits != 0 {
                        let col = bits.trailing_zeros() as usize;
                        let w = (!(bits >> col)).trailing_zeros() as usize;
                        let span = ((1u32 << w) - 1) << col;

                        let mut h = 1;
                        while row + h < SECTION_SIZE && rows[row + h] & span == span {
                            h += 1;
                        }
                        for r in &mut rows[row..row + h] {
                            *r &= !span;
                        }

                        let qi = lookup[row * SECTION_SIZE + col];
                        out.push(GreedyQuad {
                            face: face as u8,
                            x: (qi & 0xF) as u8,
                            y: (qi >> 8 & 0xF) as u8,
                            z: (qi >> 4 & 0xF) as u8,
                            width: w as u8,
                            height: h as u8,
                            state,
                        });
                        bits = rows[row];
                    }
                }
            }
        }
    }
}
