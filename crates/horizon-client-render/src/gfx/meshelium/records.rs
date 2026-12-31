// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/SectionRecord.java

use super::quad_facing::OFFSETS_LENGTH;
use super::section_encoder::EncodedSectionMesh;



pub const SECTION_SIZE: u64 = 32;
pub const SECTIONS_PER_REGION: usize = 256;
pub const BYTES_PER_REGION: u64 = SECTION_SIZE * SECTIONS_PER_REGION as u64;
pub const HIDE_BIT: u32 = 17;



pub type SectionRecord = [u32; 8];



#[derive(Clone, Copy, Debug)]
pub struct SectionHeader {
    pub chunk: [i32; 3],
    pub geom_min: [i32; 3],
    pub geom_size: [i32; 3],
    pub hidden: bool,
    pub compacted_section_id: u32,
    pub scale_tag: u32,
    pub terrain_address: u32,
    pub offsets: [u16; OFFSETS_LENGTH],
}



impl SectionHeader {
    pub fn of_mesh(
        chunk: [i32; 3],
        mesh: &EncodedSectionMesh,
        hidden: bool,
        compacted_section_id: u32,
        terrain_address: u32,
    ) -> Self {
        Self {
            chunk,
            geom_min: mesh.min,
            geom_size: mesh.size,
            hidden,
            compacted_section_id,
            scale_tag: 0,
            terrain_address,
            offsets: mesh.offsets,
        }
    }



    pub fn write(&self) -> SectionRecord {
        check_signed("chunk x", self.chunk[0], 24);
        check_signed("chunk y", self.chunk[1], 9);
        check_signed("chunk z", self.chunk[2], 24);
        for value in self.geom_min.into_iter().chain(self.geom_size) {
            check_range("geometry nibble", value, 15);
        }
        assert!(
            self.compacted_section_id <= 255,
            "compacted_section_id must be 0..255, got {}",
            self.compacted_section_id
        );
        assert!(
            self.scale_tag <= 63,
            "scale_tag must be 0..63, got {}",
            self.scale_tag
        );
        let axis = |i: usize, chunk: i32| {
            (chunk << 8 | self.geom_size[i] << 4 | self.geom_min[i]).cast_unsigned()
        };
        let py = axis(1, self.chunk[1] & 0x1FF)
            | u32::from(self.hidden) << HIDE_BIT
            | self.compacted_section_id << 18
            | self.scale_tag << 26;
        let pair =
            |i: usize| u32::from(self.offsets[i * 2]) | u32::from(self.offsets[i * 2 + 1]) << 16;
        [
            axis(0, self.chunk[0]),
            py,
            axis(2, self.chunk[2]),
            self.terrain_address,
            pair(0),
            pair(1),
            pair(2),
            pair(3),
        ]
    }
}



fn check_signed(what: &str, value: i32, bits: u32) {
    let half = 1 << (bits - 1);
    assert!(
        (-half..half).contains(&value),
        "{what} must fit signed {bits}-bit, got {value}"
    );
}



fn check_range(what: &str, value: i32, max: i32) {
    assert!(
        (0..=max).contains(&value),
        "{what} must be 0..{max}, got {value}"
    );
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn section_words_match_hand_computed_values() {
        let record = SectionHeader {
            chunk: [-2, -4, 5],
            geom_min: [1, 2, 3],
            geom_size: [14, 13, 12],
            hidden: true,
            compacted_section_id: 255,
            scale_tag: 0,
            terrain_address: 0x0123_4567,
            offsets: [1, 2, 3, 4, 5, 6, 7, 0xFFFF],
        }
        .write();
        assert_eq!(
            record,
            [
                0xFFFF_FEE1,
                0x03FF_FCD2,
                0x0000_05C3,
                0x0123_4567,
                0x0002_0001,
                0x0004_0003,
                0x0006_0005,
                0xFFFF_0007,
            ]
        );
        assert_eq!((record[1] << 15).cast_signed() >> 23, -4);
    }



    #[test]
    #[should_panic(expected = "chunk y must fit signed 9-bit")]
    fn section_rows_out_of_range_are_refused() {
        SectionHeader {
            chunk: [0, 256, 0],
            geom_min: [0; 3],
            geom_size: [0; 3],
            hidden: false,
            compacted_section_id: 0,
            scale_tag: 0,
            terrain_address: 1,
            offsets: [0; 8],
        }
        .write();
    }
}
