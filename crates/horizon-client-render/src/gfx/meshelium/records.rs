// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/SectionRecord.java
//   common/src/main/java/com/deds/meshelium/terrain/RegionRecord.java

use super::quad_facing::OFFSETS_LENGTH;
use super::section_encoder::EncodedSectionMesh;



pub const SECTION_SIZE: u64 = 32;
pub const SECTIONS_PER_REGION: usize = 256;
pub const BYTES_PER_REGION: u64 = SECTION_SIZE * SECTIONS_PER_REGION as u64;
pub const HIDE_BIT: u32 = 17;
pub const REGION_META_SIZE: u64 = 16;
pub const MAX_TRANSFORMATION_SIZE_BITS: u32 = 10;
pub const MAX_TRANSFORMATION_COUNT: u32 = 1 << MAX_TRANSFORMATION_SIZE_BITS;
pub const REGION_TOMBSTONE: RegionRecord = [u64::MAX; 2];



pub type SectionRecord = [u32; 8];
pub type RegionRecord = [u64; 2];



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



#[derive(Clone, Copy, Debug)]
pub struct RegionMeta {
    pub region: [i32; 3],
    pub local_min: [i32; 3],
    pub size: [i32; 3],
    pub last_idx: i32,
    pub transformation_id: u32,
}



impl RegionMeta {
    pub fn write(&self) -> RegionRecord {
        for (axis, max) in [7, 3, 7].into_iter().enumerate() {
            check_range("local_min", self.local_min[axis], max);
            check_range("size", self.size[axis], max);
        }
        check_range("last_idx", self.last_idx, 255);
        assert!(
            self.transformation_id < MAX_TRANSFORMATION_COUNT,
            "transformation_id out of bounds: {}",
            self.transformation_id
        );
        let absolute = |axis: usize, shift: u32| {
            let value = (i64::from(self.region[axis]) << shift) + i64::from(self.local_min[axis]);
            assert!(
                (-(1 << 23)..1 << 23).contains(&value),
                "absolute min section exceeds the signed 24-bit budget: {value}"
            );
            value.cast_unsigned() & 0xFF_FFFF
        };
        let size =
            (self.size[1] as u64) << 62 | (self.size[0] as u64) << 59 | (self.size[2] as u64) << 56;
        let count = (self.last_idx as u64) << 48;
        let x = absolute(0, 3) << 24;
        let y = absolute(1, 2);
        let z = absolute(2, 3) << (64 - 24);
        let transformation =
            u64::from(self.transformation_id) << (64 - 24 - MAX_TRANSFORMATION_SIZE_BITS);
        [size | count | x | y, z | transformation]
    }
}



pub fn region_from_occupancy(
    occupied: impl Fn(usize) -> bool,
    region: [i32; 3],
    transformation_id: u32,
) -> RegionRecord {
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    let mut last_idx = -1;
    for i in (0..256).filter(|&i| occupied(i as usize)) {
        for (axis, v) in [i & 7, i >> 6, (i >> 3) & 7].into_iter().enumerate() {
            min[axis] = min[axis].min(v);
            max[axis] = max[axis].max(v);
        }
        last_idx = i;
    }
    assert!(last_idx >= 0, "empty region, write the tombstone instead");
    RegionMeta {
        region,
        local_min: min,
        size: std::array::from_fn(|axis| max[axis] - min[axis]),
        last_idx,
        transformation_id,
    }
    .write()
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
    fn region_words_match_hand_computed_values() {
        let record = RegionMeta {
            region: [1, -1, -2],
            local_min: [2, 1, 3],
            size: [4, 2, 1],
            last_idx: 200,
            transformation_id: 5,
        }
        .write();
        assert_eq!(record, [0xA1C8_0000_0AFF_FFFD, 0xFFFF_F301_4000_0000]);
        let occupied = [2 | 3 << 3 | 1 << 6, 6 | 4 << 3 | 3 << 6];
        assert_eq!(
            region_from_occupancy(|i| occupied.contains(&i), [1, -1, -2], 5),
            [0xA1E6_0000_0AFF_FFFD, 0xFFFF_F301_4000_0000]
        );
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
