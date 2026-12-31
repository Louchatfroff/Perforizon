// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/host/RegionStore.java
//   common/src/main/java/com/deds/meshelium/terrain/host/TerrainGpuHost.java

use super::records::{
    BYTES_PER_REGION, REGION_META_SIZE, RegionRecord, SECTION_SIZE, SECTIONS_PER_REGION,
    SectionHeader, SectionRecord, region_from_occupancy,
};
use super::section_encoder::EncodedSectionMesh;
use super::segmented_manager::IdProvider;
use std::collections::HashMap;



const NONE: i16 = -1;



pub trait TerrainGpuHost {
    fn stage_section_records(&mut self, data: &[SectionRecord], byte_offset: u64) -> bool;
    fn stage_region_record(&mut self, data: &RegionRecord, byte_offset: u64) -> bool;
    fn fill_section_block_zero(&mut self, byte_offset: u64, bytes: u64);
    fn fill_region_tombstone(&mut self, byte_offset: u64);
}



struct Region<O> {
    id: u32,
    pos: [i32; 3],
    count: usize,
    pos2id: [i16; 256],
    id2pos: [i16; 256],
    owner_by_pos: [Option<O>; 256],
    mirror: Box<[SectionRecord; SECTIONS_PER_REGION]>,
    retained_mask: [u32; 8],
    dirty: bool,
    dirty_min_slot: usize,
    dirty_max_slot: usize,
}



impl<O: Copy> Region<O> {
    fn new(id: u32, pos: [i32; 3]) -> Self {
        Self {
            id,
            pos,
            count: 0,
            pos2id: [NONE; 256],
            id2pos: [NONE; 256],
            owner_by_pos: [None; 256],
            mirror: Box::new([[0; 8]; SECTIONS_PER_REGION]),
            retained_mask: [0; 8],
            dirty: false,
            dirty_min_slot: usize::MAX,
            dirty_max_slot: 0,
        }
    }



    fn mark_slot_dirty(&mut self, slot: usize) {
        self.dirty_min_slot = self.dirty_min_slot.min(slot);
        self.dirty_max_slot = self.dirty_max_slot.max(slot);
    }
}



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assignment<O> {
    pub region_id: u32,
    pub slot: u32,
    pub previous_owner: Option<O>,
}



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionSnapshot {
    pub id: u32,
    pub pos: [i32; 3],
    pub count: u32,
    pub occ_min: u32,
    pub occ_max: u32,
}



pub struct RegionStore<O> {
    max_regions: u32,
    ids: IdProvider,
    by_key: HashMap<u64, Region<O>>,
    dirty_regions: Vec<u64>,
    tombstone_pending: Vec<u32>,
}



pub fn region_key(section: [i32; 3]) -> u64 {
    let part = |v: i32| u64::from(v.cast_unsigned()) & 0x1F_FFFF;
    part(section[0] >> 3) << 42 | part(section[1] >> 2) << 21 | part(section[2] >> 3)
}



pub fn pos_key(section: [i32; 3]) -> usize {
    ((section[1] & 3) << 6 | (section[2] & 7) << 3 | (section[0] & 7)) as usize
}



impl<O: Copy + PartialEq> RegionStore<O> {
    pub fn new(max_regions: u32) -> Self {
        Self {
            max_regions,
            ids: IdProvider::default(),
            by_key: HashMap::new(),
            dirty_regions: Vec::new(),
            tombstone_pending: Vec::new(),
        }
    }



    pub fn grow_max_regions(&mut self, max_regions: u32) {
        self.max_regions = self.max_regions.max(max_regions);
    }



    pub fn has_capacity_for(&mut self, section: [i32; 3]) -> bool {
        if self.by_key.contains_key(&region_key(section)) {
            return true;
        }
        let id = self.ids.provide();
        self.ids.release(id);
        id < self.max_regions
    }



    pub fn is_occupied(&self, section: [i32; 3]) -> bool {
        self.by_key
            .get(&region_key(section))
            .is_some_and(|region| region.owner_by_pos[pos_key(section)].is_some())
    }



    pub fn add_or_replace(
        &mut self,
        section: [i32; 3],
        mesh: &EncodedSectionMesh,
        terrain_address: u32,
        owner: O,
    ) -> Option<Assignment<O>> {
        let key = region_key(section);
        if !self.by_key.contains_key(&key) {
            let id = self.ids.provide();
            if id >= self.max_regions {
                self.ids.release(id);
                return None;
            }
            let pos = [section[0] >> 3, section[1] >> 2, section[2] >> 3];
            self.by_key.insert(key, Region::new(id, pos));
        }
        let region = self.by_key.get_mut(&key)?;
        let pos_key = pos_key(section);
        let previous_owner = region.owner_by_pos[pos_key].replace(owner);
        if region.pos2id[pos_key] == NONE {
            region.pos2id[pos_key] = region.count as i16;
            region.id2pos[region.count] = pos_key as i16;
            region.count += 1;
        }
        let slot = region.pos2id[pos_key] as usize;
        region.retained_mask[pos_key >> 5] &= !(1 << (pos_key & 31));
        region.mirror[slot] =
            SectionHeader::of_mesh(section, mesh, false, slot as u32, terrain_address).write();
        region.mark_slot_dirty(slot);
        if !std::mem::replace(&mut region.dirty, true) {
            self.dirty_regions.push(key);
        }
        Some(Assignment {
            region_id: region.id,
            slot: slot as u32,
            previous_owner,
        })
    }



    pub fn remove(&mut self, section: [i32; 3], owner: O) -> Option<O> {
        let key = region_key(section);
        let pos_key = pos_key(section);
        let region = self.by_key.get_mut(&key)?;
        if region.owner_by_pos[pos_key] != Some(owner) {
            return None;
        }
        let slot = region.pos2id[pos_key] as usize;
        let last = region.count - 1;
        let mut moved_owner = None;
        if slot != last {
            region.mirror[slot] = region.mirror[last];
            let py = &mut region.mirror[slot][1];
            *py = (*py & !(0xFF << 18)) | (slot as u32) << 18;
            let moved_pos = region.id2pos[last];
            moved_owner = region.owner_by_pos[moved_pos as usize];
            region.pos2id[moved_pos as usize] = slot as i16;
            region.id2pos[slot] = moved_pos;
        }
        region.mirror[last] = [0; 8];
        region.pos2id[pos_key] = NONE;
        region.id2pos[last] = NONE;
        region.owner_by_pos[pos_key] = None;
        region.retained_mask[pos_key >> 5] &= !(1 << (pos_key & 31));
        region.count = last;
        region.mark_slot_dirty(slot);
        region.mark_slot_dirty(last);
        if last == 0 {
            let id = region.id;
            self.by_key.remove(&key);
            self.dirty_regions.retain(|&dirty| dirty != key);
            self.ids.release(id);
            self.tombstone_pending.push(id);
        } else if !std::mem::replace(&mut region.dirty, true) {
            self.dirty_regions.push(key);
        }
        moved_owner
    }



    pub fn commit_dirty(&mut self, gpu: &mut impl TerrainGpuHost) {
        for id in self.tombstone_pending.drain(..) {
            gpu.fill_section_block_zero(u64::from(id) * BYTES_PER_REGION, BYTES_PER_REGION);
            gpu.fill_region_tombstone(u64::from(id) * REGION_META_SIZE);
        }
        let by_key = &mut self.by_key;
        self.dirty_regions.retain(|key| {
            let Some(region) = by_key.get_mut(key) else {
                return false;
            };
            let (min, max) = (region.dirty_min_slot, region.dirty_max_slot);
            let section_offset =
                u64::from(region.id) * BYTES_PER_REGION + min as u64 * SECTION_SIZE;
            if !gpu.stage_section_records(&region.mirror[min..=max], section_offset) {
                return true;
            }
            let record = region_from_occupancy(|p| region.pos2id[p] != NONE, region.pos, 0);
            if !gpu.stage_region_record(&record, u64::from(region.id) * REGION_META_SIZE) {
                return true;
            }
            region.dirty = false;
            region.dirty_min_slot = usize::MAX;
            region.dirty_max_slot = 0;
            false
        });
    }



    pub fn snapshot_regions(&self, out: &mut Vec<RegionSnapshot>) {
        out.clear();
        out.extend(self.by_key.values().map(|region| {
            let mut min = [8, 4, 8];
            let mut max = [0, 0, 0];
            for p in (0..256).filter(|&p| region.pos2id[p as usize] != NONE) {
                for (axis, v) in [p & 7, p >> 6, (p >> 3) & 7].into_iter().enumerate() {
                    min[axis] = min[axis].min(v);
                    max[axis] = max[axis].max(v);
                }
            }
            RegionSnapshot {
                id: region.id,
                pos: region.pos,
                count: region.count as u32,
                occ_min: min[0] | min[1] << 8 | min[2] << 16,
                occ_max: max[0] | max[1] << 8 | max[2] << 16,
            }
        }));
    }



    pub fn global_section_index(&self, section: [i32; 3], owner: O) -> Option<u32> {
        let region = self.by_key.get(&region_key(section))?;
        let pos_key = pos_key(section);
        (region.owner_by_pos[pos_key] == Some(owner))
            .then(|| region.id << 8 | region.pos2id[pos_key] as u32)
    }



    pub fn set_retained(&mut self, section: [i32; 3], owner: O, retained_now: bool) -> bool {
        let pos_key = pos_key(section);
        let Some(region) = self
            .by_key
            .get_mut(&region_key(section))
            .filter(|region| region.owner_by_pos[pos_key] == Some(owner))
        else {
            return false;
        };
        let word = &mut region.retained_mask[pos_key >> 5];
        let bit = 1 << (pos_key & 31);
        if (*word & bit != 0) == retained_now {
            return false;
        }
        *word ^= bit;
        true
    }



    pub fn snapshot_retained_masks(&self, out: &mut Vec<[u32; 8]>) {
        out.clear();
        out.extend(self.by_key.values().map(|region| region.retained_mask));
    }



    pub fn region_count(&self) -> usize {
        self.by_key.len()
    }



    pub fn dirty_region_count(&self) -> usize {
        self.dirty_regions.len() + self.tombstone_pending.len()
    }
}



#[cfg(test)]
mod tests {
    use super::*;



    #[derive(Default)]
    struct Host {
        sections: Vec<(u64, Vec<SectionRecord>)>,
        regions: Vec<u64>,
        tombstones: Vec<u64>,
        full: bool,
    }



    impl TerrainGpuHost for Host {
        fn stage_section_records(&mut self, data: &[SectionRecord], byte_offset: u64) -> bool {
            if !self.full {
                self.sections.push((byte_offset, data.to_vec()));
            }
            !self.full
        }



        fn stage_region_record(&mut self, _: &RegionRecord, byte_offset: u64) -> bool {
            self.regions.push(byte_offset);
            true
        }



        fn fill_section_block_zero(&mut self, byte_offset: u64, _: u64) {
            self.tombstones.push(byte_offset);
        }



        fn fill_region_tombstone(&mut self, byte_offset: u64) {
            self.tombstones.push(byte_offset);
        }
    }



    const MESH: EncodedSectionMesh = EncodedSectionMesh {
        quad_count: 1,
        offsets: [1, 0, 0, 0, 0, 0, 0, 0],
        bucket_starts: [0, 1, 1, 1, 1, 1, 1],
        min: [0; 3],
        size: [15; 3],
    };



    #[test]
    fn the_last_slot_fills_the_hole() {
        let mut store = RegionStore::new(1);
        let mut host = Host::default();
        let sections = [[-8, -4, -8], [-1, -1, -1], [-7, -3, -6]];
        for (i, &section) in sections.iter().enumerate() {
            let slot = store.add_or_replace(section, &MESH, 10 + i as u32, i);
            assert_eq!(slot.unwrap().slot, i as u32);
        }
        assert!(!store.has_capacity_for([0, 0, 0]));
        assert_eq!(store.add_or_replace([0, 0, 0], &MESH, 1, 9), None);
        store.commit_dirty(&mut host);
        assert_eq!(host.sections[0].0, 0);
        assert_eq!(host.sections[0].1.len(), 3);
        assert_eq!(store.remove(sections[0], 5), None);
        assert_eq!(store.remove(sections[0], 0), Some(2));
        assert_eq!(store.global_section_index(sections[2], 2), Some(0));
        host.full = true;
        store.commit_dirty(&mut host);
        assert_eq!(store.dirty_region_count(), 1);
        host.full = false;
        store.commit_dirty(&mut host);
        assert_eq!(store.dirty_region_count(), 0);
        let (offset, records) = &host.sections[1];
        assert_eq!((*offset, records.len()), (0, 3));
        assert_eq!(records[0][3], 12);
        assert_eq!((records[0][1] >> 18) & 0xFF, 0);
        assert_eq!(records[2], [0; 8]);
        let mut snapshot = Vec::new();
        store.snapshot_regions(&mut snapshot);
        assert_eq!(
            snapshot,
            [RegionSnapshot {
                id: 0,
                pos: [-1, -1, -1],
                count: 2,
                occ_min: 1 | 1 << 8 | 2 << 16,
                occ_max: 7 | 3 << 8 | 7 << 16,
            }]
        );
        store.remove(sections[1], 1);
        store.remove(sections[2], 2);
        store.commit_dirty(&mut host);
        assert_eq!(host.tombstones, [0, 0]);
        assert_eq!(store.region_count(), 0);
    }



    #[test]
    fn retained_bits_clear_on_replace() {
        let mut store = RegionStore::new(4);
        store.add_or_replace([1, 2, 3], &MESH, 1, 'a');
        assert!(store.set_retained([1, 2, 3], 'a', true));
        assert!(!store.set_retained([1, 2, 3], 'a', true));
        let mut masks = Vec::new();
        store.snapshot_retained_masks(&mut masks);
        assert_eq!(masks[0][153 >> 5], 1 << (153 & 31));
        store.add_or_replace([1, 2, 3], &MESH, 2, 'b');
        store.snapshot_retained_masks(&mut masks);
        assert_eq!(masks[0], [0; 8]);
        assert_eq!(region_key([1, 2, 3]), 0);
        assert_eq!(region_key([8, -1, 17]), 1 << 42 | 0x1F_FFFF << 21 | 2);
    }
}
