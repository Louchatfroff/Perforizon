// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/SectionMeshEncoder.java
//   common/src/main/java/com/deds/meshelium/terrain/EncodedSectionMesh.java

use super::quad_facing::{
    BUCKET_COUNT, OFFSETS_LENGTH, TRANSLUCENT_SLOT, bucket_starts, to_offsets,
};
use super::vertex_codec::{
    EncodedQuad, TerrainQuad, decode_position, encode_position, encode_quad,
};



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EncodedSectionMesh {
    pub quad_count: u32,
    pub offsets: [u16; OFFSETS_LENGTH],
    pub bucket_starts: [u32; BUCKET_COUNT],
    pub min: [i32; 3],
    pub size: [i32; 3],
}



impl EncodedSectionMesh {
    pub fn translucent_count(&self) -> u32 {
        u32::from(self.offsets[TRANSLUCENT_SLOT])
    }
}



pub fn encode_into(quads: &[TerrainQuad], dst: &mut Vec<EncodedQuad>) -> EncodedSectionMesh {
    assert!(
        !quads.is_empty(),
        "0-quad sections are never encoded, delete the section instead"
    );
    let mut translucent = 0;
    let mut bucket_counts = [0; BUCKET_COUNT];
    for quad in quads {
        if quad.translucent {
            translucent += 1;
        } else {
            bucket_counts[quad.facing as usize] += 1;
        }
    }
    let offsets = to_offsets(translucent, &bucket_counts);
    let starts = bucket_starts(translucent, &bucket_counts);
    let geometry_start = dst.len();
    dst.resize(geometry_start + quads.len(), [0; 16]);
    let geometry = &mut dst[geometry_start..];
    let mut next_translucent = 0;
    let mut next = starts;
    let mut bounds = Bounds::default();
    for quad in quads {
        let slot = if quad.translucent {
            &mut next_translucent
        } else {
            &mut next[quad.facing as usize]
        };
        geometry[*slot as usize] = encode_quad(quad);
        *slot += 1;
        for vertex in &quad.vertices {
            bounds.add(vertex.pos.map(|v| {
                if quad.tiled {
                    v.round()
                } else {
                    decode_position(encode_position(v))
                }
            }));
        }
    }
    let (min, size) = bounds.clamp_like_repackager();
    EncodedSectionMesh {
        quad_count: quads.len() as u32,
        offsets,
        bucket_starts: starts,
        min,
        size,
    }
}



struct Bounds {
    min: [i32; 3],
    max: [i32; 3],
}



impl Default for Bounds {
    fn default() -> Self {
        Self {
            min: [2000; 3],
            max: [-2000; 3],
        }
    }
}



impl Bounds {
    fn add(&mut self, pos: [f32; 3]) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(pos[axis].floor() as i32);
            self.max[axis] = self.max[axis].max(pos[axis].ceil() as i32);
        }
    }



    fn clamp_like_repackager(self) -> ([i32; 3], [i32; 3]) {
        let min = self.min.map(|v| v.clamp(0, 15));
        let max = self.max.map(|v| v.clamp(0, 16));
        let size = std::array::from_fn(|axis| (max[axis] - min[axis] - 1).clamp(0, 15));
        (min, size)
    }
}



#[cfg(test)]
mod tests {
    use super::super::quad_facing::QuadFacing;
    use super::super::vertex_codec::TerrainVertex;
    use super::*;



    fn quad(facing: QuadFacing, translucent: bool, layer: u16, at: [f32; 3]) -> TerrainQuad {
        let v = |x: f32, z: f32| TerrainVertex {
            pos: [at[0] + x, at[1], at[2] + z],
            uv: [x, z],
            color_abgr: 0xFFFF_FFFF,
            block_light: 8,
            sky_light: 248,
        };
        TerrainQuad {
            facing,
            translucent,
            alpha_cutoff_index: u32::from(translucent),
            mip: true,
            vertices: [v(0.0, 0.0), v(0.0, 1.0), v(1.0, 1.0), v(1.0, 0.0)],
            repeat_u: 1,
            repeat_v: 1,
            tiled: false,
            layer,
            emission: 0,
        }
    }



    #[test]
    fn translucent_first_then_buckets_in_order_and_stable() {
        let quads = [
            quad(QuadFacing::Unassigned, false, 1, [2.0, 3.0, 4.0]),
            quad(QuadFacing::PosY, false, 2, [2.0, 3.0, 4.0]),
            quad(QuadFacing::PosY, true, 3, [2.0, 3.0, 4.0]),
            quad(QuadFacing::PosX, false, 4, [9.0, 6.5, 4.0]),
            quad(QuadFacing::PosY, false, 5, [2.0, 3.0, 4.0]),
            quad(QuadFacing::NegZ, true, 6, [2.0, 3.0, 4.0]),
        ];
        let mut dst = vec![[7; 16]];
        let mesh = encode_into(&quads, &mut dst);
        assert_eq!(dst[0], [7; 16]);
        let layers: Vec<u32> = dst[1..].iter().map(|q| (q[5] >> 16) & 0xFF).collect();
        assert_eq!(layers, [3, 6, 4, 2, 5, 1]);
        assert_eq!(mesh.offsets, [1, 2, 0, 0, 0, 0, 1, 2]);
        assert_eq!(mesh.bucket_starts, [2, 3, 5, 5, 5, 5, 5]);
        assert_eq!(mesh.translucent_count(), 2);
        assert_eq!(mesh.min, [2, 3, 4]);
        assert_eq!(mesh.size, [7, 3, 0]);
    }



    #[test]
    fn bounds_stay_inside_the_record_nibbles() {
        let mesh = encode_into(
            &[
                quad(QuadFacing::PosY, false, 0, [-1.0, 16.0, 0.0]),
                quad(QuadFacing::PosY, false, 0, [16.0, 0.0, 15.0]),
            ],
            &mut Vec::new(),
        );
        assert_eq!(mesh.min, [0, 0, 0]);
        assert_eq!(mesh.size, [15, 15, 15]);
    }
}
