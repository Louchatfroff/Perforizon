// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/QuadFacing.java
//   common/src/main/java/com/deds/meshelium/terrain/QuadFacingBuckets.java

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum QuadFacing {
    PosX,
    PosY,
    PosZ,
    NegX,
    NegY,
    NegZ,
    Unassigned,
}



impl QuadFacing {
    pub const ALL: [Self; BUCKET_COUNT] = [
        Self::PosX,
        Self::PosY,
        Self::PosZ,
        Self::NegX,
        Self::NegY,
        Self::NegZ,
        Self::Unassigned,
    ];



    pub fn visible_from(self, rel_chunk: [i32; 3]) -> bool {
        match self {
            Self::PosX => rel_chunk[0] <= 0,
            Self::PosY => rel_chunk[1] <= 0,
            Self::PosZ => rel_chunk[2] <= 0,
            Self::NegX => rel_chunk[0] >= 0,
            Self::NegY => rel_chunk[1] >= 0,
            Self::NegZ => rel_chunk[2] >= 0,
            Self::Unassigned => true,
        }
    }
}



pub const BUCKET_COUNT: usize = 7;
pub const OFFSETS_LENGTH: usize = 8;
pub const TRANSLUCENT_SLOT: usize = 7;



pub fn bucket_starts(translucent_count: u32, bucket_counts: &[u32; BUCKET_COUNT]) -> [u32; 7] {
    let mut fr = translucent_count;
    bucket_counts.map(|count| {
        let start = fr;
        fr += count;
        start
    })
}



pub fn to_offsets(
    translucent_count: u32,
    bucket_counts: &[u32; BUCKET_COUNT],
) -> [u16; OFFSETS_LENGTH] {
    let mut offsets = [0; OFFSETS_LENGTH];
    for (offset, &count) in offsets.iter_mut().zip(bucket_counts) {
        *offset = to_u16(count, "bucket quad count");
    }
    offsets[TRANSLUCENT_SLOT] = to_u16(translucent_count, "translucent quad count");
    offsets
}



fn to_u16(value: u32, what: &str) -> u16 {
    u16::try_from(value).unwrap_or_else(|_| panic!("{what} must fit u16, got {value}"))
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn buckets_follow_the_translucent_prefix() {
        let counts = [1, 2, 3, 4, 5, 6, 7];
        assert_eq!(bucket_starts(10, &counts), [10, 11, 13, 16, 20, 25, 31]);
        assert_eq!(to_offsets(10, &counts), [1, 2, 3, 4, 5, 6, 7, 10]);
    }



    #[test]
    fn facings_are_visible_from_their_side_and_their_own_chunk() {
        assert!(QuadFacing::PosX.visible_from([-1, 0, 0]));
        assert!(!QuadFacing::PosX.visible_from([1, 0, 0]));
        assert!(QuadFacing::NegZ.visible_from([0, 0, 1]));
        assert!(!QuadFacing::NegY.visible_from([0, -1, 0]));
        assert!(QuadFacing::PosY.visible_from([5, 0, 5]));
        assert!(QuadFacing::Unassigned.visible_from([9, 9, 9]));
    }
}
