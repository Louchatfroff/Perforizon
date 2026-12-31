// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/SegmentedManager.java
//   common/src/main/java/com/deds/meshelium/terrain/IdProvider.java

use std::collections::BTreeSet;



const ADDR_BITS: u32 = 34;
const SIZE_BITS: u32 = 64 - ADDR_BITS;
const SIZE_MSK: u64 = (1 << SIZE_BITS) - 1;
const ADDR_MSK: u64 = (1 << ADDR_BITS) - 1;



pub struct SegmentedManager {
    free: BTreeSet<u64>,
    taken: BTreeSet<u64>,
    size_limit: u64,
    total_size: u64,
}



impl SegmentedManager {
    pub fn new(size_limit: u64) -> Self {
        Self {
            free: BTreeSet::new(),
            taken: BTreeSet::new(),
            size_limit,
            total_size: 0,
        }
    }



    pub fn size(&self) -> u64 {
        self.total_size
    }



    pub fn set_limit(&mut self, size: u64) {
        self.size_limit = size;
    }



    pub fn alloc(&mut self, size: u32) -> Option<u64> {
        assert!(size != 0);
        let size = u64::from(size);
        let Some(&slot) = self.free.range(size << ADDR_BITS..).next() else {
            let addr = self.total_size;
            if self.total_size + size > self.size_limit {
                return None;
            }
            self.total_size += size;
            self.taken.insert(addr << SIZE_BITS | size);
            return Some(addr);
        };
        self.free.remove(&slot);
        let addr = slot & ADDR_MSK;
        let slot_size = slot >> ADDR_BITS;
        self.taken.insert(addr << SIZE_BITS | size);
        if slot_size != size {
            self.free
                .insert((slot_size - size) << ADDR_BITS | (addr + size));
        }
        Some(addr)
    }



    fn taken_slot(&self, addr: u64) -> u64 {
        let addr = addr & ADDR_MSK;
        self.taken
            .range(addr << SIZE_BITS..)
            .next()
            .copied()
            .filter(|slot| slot >> SIZE_BITS == addr)
            .unwrap_or_else(|| panic!("address {addr} is not allocated"))
    }



    pub fn free(&mut self, addr: u64) -> u32 {
        let taken = self.taken_slot(addr);
        let addr = taken >> SIZE_BITS;
        let size = taken & SIZE_MSK;
        self.taken.remove(&taken);
        let mut start = addr;
        let mut length = size;
        if let Some(&prev) = self.taken.range(..taken).next_back() {
            let end_addr = (prev >> SIZE_BITS) + (prev & SIZE_MSK);
            if end_addr != addr {
                let delta = addr - end_addr;
                self.free.remove(&(delta << ADDR_BITS | end_addr));
                start = end_addr;
                length += delta;
            }
        } else if self.free.remove(&(addr << ADDR_BITS)) {
            start = 0;
            length = addr + size;
        }
        let Some(&next) = self.taken.range(taken..).next() else {
            self.total_size -= length;
            return size as u32;
        };
        let end_addr = start + length;
        let next_addr = next >> SIZE_BITS;
        if end_addr != next_addr {
            let delta = next_addr - end_addr;
            self.free.remove(&(delta << ADDR_BITS | end_addr));
            length += delta;
        }
        self.free.insert(length << ADDR_BITS | start);
        size as u32
    }



    pub fn expand(&mut self, addr: u64, extra: u32) -> bool {
        let slot = self.taken_slot(addr);
        let extra = u64::from(extra);
        let updated_slot = slot + extra;
        if let Some(&next) = self.taken.range(slot + 1..).next() {
            let end_addr = (slot >> SIZE_BITS) + (slot & SIZE_MSK);
            let delta = (next >> SIZE_BITS) - end_addr;
            if extra > delta {
                return false;
            }
            self.free.remove(&(delta << ADDR_BITS | end_addr));
            if extra != delta {
                self.free
                    .insert((delta - extra) << ADDR_BITS | (end_addr + extra));
            }
        } else {
            if self.total_size + extra > self.size_limit {
                return false;
            }
            self.total_size += extra;
        }
        self.taken.remove(&slot);
        self.taken.insert(updated_slot);
        true
    }



    pub fn size_of(&self, addr: u64) -> u64 {
        self.taken_slot(addr) & SIZE_MSK
    }
}



#[derive(Default)]
pub struct IdProvider {
    cid: u32,
    free: BTreeSet<u32>,
}



impl IdProvider {
    pub fn provide(&mut self) -> u32 {
        self.free.pop_first().unwrap_or_else(|| {
            self.cid += 1;
            self.cid - 1
        })
    }



    pub fn release(&mut self, id: u32) {
        self.free.insert(id);
        while self.free.last().is_some_and(|last| last + 1 == self.cid) {
            self.free.pop_last();
            self.cid -= 1;
        }
    }



    pub fn max_index(&self) -> u32 {
        self.cid
    }
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn best_fit_split_coalesce_and_tail_shrink() {
        let mut m = SegmentedManager::new(100);
        assert_eq!(m.alloc(10), Some(0));
        assert_eq!(m.alloc(4), Some(10));
        assert_eq!(m.alloc(6), Some(14));
        assert_eq!(m.alloc(5), Some(20));
        assert_eq!(m.alloc(80), None);
        assert_eq!(m.free(0), 10);
        assert_eq!(m.free(14), 6);
        assert_eq!(m.alloc(5), Some(14));
        assert!(!m.expand(14, 2));
        assert!(m.expand(14, 1));
        assert_eq!(m.size_of(14), 6);
        assert_eq!(m.free(10), 4);
        assert_eq!(m.alloc(14), Some(0));
        assert_eq!(m.free(20), 5);
        assert_eq!(m.size(), 20);
        assert_eq!(m.free(14), 6);
        assert_eq!(m.free(0), 14);
        assert_eq!(m.size(), 0);
        assert!(m.free.is_empty() && m.taken.is_empty());
    }



    #[test]
    fn random_churn_keeps_the_free_list_exact() {
        let mut m = SegmentedManager::new(4096);
        let mut live: Vec<(u64, u32)> = Vec::new();
        let mut seed = 0x1234_5678u32;
        for _ in 0..20_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let r = seed >> 8;
            if r & 1 == 0 || live.is_empty() {
                let size = (r >> 1) % 60 + 1;
                if let Some(addr) = m.alloc(size) {
                    assert!(
                        live.iter()
                            .all(|&(a, s)| addr + u64::from(size) <= a || a + u64::from(s) <= addr)
                    );
                    live.push((addr, size));
                }
            } else {
                let (addr, size) = live.swap_remove((r >> 1) as usize % live.len());
                assert_eq!(m.free(addr), size);
            }
            let used: u64 = live.iter().map(|&(_, s)| u64::from(s)).sum();
            let free: u64 = m.free.iter().map(|slot| slot >> ADDR_BITS).sum();
            assert_eq!(used + free, m.size());
        }
    }



    #[test]
    fn ids_are_reused_lowest_first_and_the_tail_is_trimmed() {
        let mut ids = IdProvider::default();
        assert_eq!([ids.provide(), ids.provide(), ids.provide()], [0, 1, 2]);
        ids.release(0);
        ids.release(1);
        assert_eq!(ids.max_index(), 3);
        assert_eq!(ids.provide(), 0);
        ids.release(2);
        assert_eq!(ids.max_index(), 1);
    }
}
