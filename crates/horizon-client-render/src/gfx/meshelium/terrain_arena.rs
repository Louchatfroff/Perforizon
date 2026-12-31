// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Derived from Nvidium by MCRcortex (LGPL-3.0), https://github.com/MCRcortex/nvidium
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/TerrainArena.java
//   common/src/main/java/com/deds/meshelium/terrain/ArenaBacking.java
//   common/src/main/java/com/deds/meshelium/terrain/TranslucentPrefix.java

use super::segmented_manager::SegmentedManager;
use super::vertex_codec::{EncodedQuad, QUAD_STRIDE};
use std::collections::HashSet;



const QUAD_BYTES: u64 = QUAD_STRIDE as u64;



struct Block<B> {
    segments: SegmentedManager,
    backing: B,
    physical_quads: u64,
}



pub struct TerrainArena<B> {
    blocks: Vec<Block<B>>,
    block_quads: u64,
    block_shift: u32,
    max_blocks: usize,
    live_quads: u64,
    live_allocations: u32,
    pending_free_list: Vec<u32>,
    pending_free_set: HashSet<u32>,
    pending_quads: u64,
}



impl<B> TerrainArena<B> {
    pub fn new(
        memory_bytes: u64,
        block_bytes: u64,
        max_blocks: usize,
        allocate: impl FnOnce(u64) -> B,
    ) -> Self {
        assert!(memory_bytes > 0, "memory_bytes must be positive");
        assert!(
            block_bytes >= QUAD_BYTES && block_bytes.is_power_of_two(),
            "block_bytes must be a power of two >= {QUAD_BYTES}, got {block_bytes}"
        );
        assert!(max_blocks >= 1, "max_blocks must be >= 1");
        let block_quads = block_bytes / QUAD_BYTES;
        let mut arena = Self {
            blocks: Vec::with_capacity(max_blocks),
            block_quads,
            block_shift: block_quads.trailing_zeros(),
            max_blocks,
            live_quads: 0,
            live_allocations: 0,
            pending_free_list: Vec::new(),
            pending_free_set: HashSet::new(),
            pending_quads: 0,
        };
        let first_bytes = memory_bytes.min(block_bytes);
        arena.commit_block(allocate(first_bytes), first_bytes);
        assert_eq!(arena.alloc_quads(1), Some(0), "reserved quad 0");
        arena
    }



    fn commit_block(&mut self, backing: B, physical_bytes: u64) {
        let quads = physical_bytes / QUAD_BYTES;
        assert!(
            quads <= self.block_quads,
            "block physical quads {quads} exceeds the block address stride {}",
            self.block_quads
        );
        self.blocks.push(Block {
            segments: SegmentedManager::new(quads),
            backing,
            physical_quads: quads,
        });
    }



    pub fn alloc_quads(&mut self, quad_count: u32) -> Option<u32> {
        assert!(quad_count > 0, "quad_count must be positive");
        if u64::from(quad_count) > self.block_quads {
            return None;
        }
        for (b, block) in self.blocks.iter_mut().enumerate() {
            if let Some(local) = block.segments.alloc(quad_count) {
                self.live_quads += u64::from(quad_count);
                self.live_allocations += 1;
                return Some(((b as u64) << self.block_shift | local) as u32);
            }
        }
        None
    }



    pub fn block_of(&self, addr: u32) -> usize {
        (u64::from(addr) >> self.block_shift) as usize
    }



    fn local_of(&self, addr: u32) -> u64 {
        u64::from(addr) & (self.block_quads - 1)
    }



    fn quads_of(&self, addr: u32) -> u64 {
        self.blocks[self.block_of(addr)]
            .segments
            .size_of(self.local_of(addr))
    }



    pub fn free(&mut self, addr: u32) {
        let size = self.quads_of(addr);
        assert!(
            self.pending_free_set.insert(addr),
            "double free of quad address {addr}"
        );
        self.pending_free_list.push(addr);
        self.pending_quads += size;
        self.live_quads -= size;
        self.live_allocations -= 1;
    }



    pub fn release_pending(&mut self) -> usize {
        let released = self.pending_free_list.len();
        for i in 0..released {
            let addr = self.pending_free_list[i];
            let (block, local) = (self.block_of(addr), self.local_of(addr));
            self.blocks[block].segments.free(local);
        }
        self.pending_free_list.clear();
        self.pending_free_set.clear();
        self.pending_quads = 0;
        released
    }



    pub fn grow(&mut self, new_last_block_bytes: u64, new_backing: B) {
        let quads = new_last_block_bytes / QUAD_BYTES;
        let block_quads = self.block_quads;
        let last = self.last_block_mut();
        assert!(
            quads > last.physical_quads && quads <= block_quads,
            "arena grow {} -> {quads} quads is not a growth inside a block of {block_quads}",
            last.physical_quads
        );
        last.backing = new_backing;
        last.physical_quads = quads;
        last.segments.set_limit(quads);
    }



    pub fn shrink_last_block(&mut self, new_last_block_bytes: u64, new_backing: B) {
        let quads = new_last_block_bytes / QUAD_BYTES;
        let last = self.last_block_mut();
        assert!(
            quads < last.physical_quads && quads >= last.segments.size(),
            "arena shrink {} -> {quads} quads is not a shrink above the live extent of {}",
            last.physical_quads,
            last.segments.size()
        );
        last.backing = new_backing;
        last.physical_quads = quads;
        last.segments.set_limit(quads);
    }



    pub fn append_block(
        &mut self,
        block_bytes: u64,
        allocate: impl FnOnce(u64) -> Option<B>,
    ) -> bool {
        if self.blocks.len() >= self.max_blocks {
            return false;
        }
        let Some(backing) = allocate(block_bytes) else {
            return false;
        };
        self.commit_block(backing, block_bytes);
        true
    }



    fn last_block(&self) -> &Block<B> {
        &self.blocks[self.blocks.len() - 1]
    }



    fn last_block_mut(&mut self) -> &mut Block<B> {
        let last = self.blocks.len() - 1;
        &mut self.blocks[last]
    }



    pub fn last_block_extent_bytes(&self) -> u64 {
        self.last_block().segments.size() * QUAD_BYTES
    }



    pub fn last_block_bytes(&self) -> u64 {
        self.last_block().physical_quads * QUAD_BYTES
    }



    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }



    pub fn block_bytes(&self) -> u64 {
        self.block_quads * QUAD_BYTES
    }



    pub fn block_shift(&self) -> u32 {
        self.block_shift
    }



    pub fn backings(&self) -> impl Iterator<Item = &B> {
        self.blocks.iter().map(|block| &block.backing)
    }



    pub fn can_reuse(&self, addr: u32, quad_count: u32) -> bool {
        assert!(
            !self.pending_free_set.contains(&addr),
            "address {addr} was freed and is pending release"
        );
        self.quads_of(addr) == u64::from(quad_count)
    }



    pub fn byte_offset_in_block(&self, addr: u32) -> u64 {
        self.local_of(addr) * QUAD_BYTES
    }



    pub fn byte_size(&self, addr: u32) -> u64 {
        self.quads_of(addr) * QUAD_BYTES
    }



    pub fn quad_limit(&self) -> u64 {
        self.blocks.iter().map(|block| block.physical_quads).sum()
    }



    pub fn memory_bytes(&self) -> u64 {
        self.quad_limit() * QUAD_BYTES
    }



    pub fn live_quads(&self) -> u64 {
        self.live_quads
    }



    pub fn live_allocation_count(&self) -> u32 {
        self.live_allocations
    }



    pub fn pending_free_count(&self) -> usize {
        self.pending_free_list.len()
    }



    pub fn pending_quads(&self) -> u64 {
        self.pending_quads
    }



    pub fn quad_extent(&self) -> u64 {
        self.blocks.iter().map(|block| block.segments.size()).sum()
    }



    pub fn empty_top_blocks(&self) -> usize {
        self.blocks[1..]
            .iter()
            .rev()
            .take_while(|block| block.segments.size() == 0)
            .count()
    }



    pub fn drop_top_block(&mut self) -> B {
        assert!(self.empty_top_blocks() > 0, "the top block is not empty");
        self.blocks.remove(self.blocks.len() - 1).backing
    }



    pub fn fragmentation(&self) -> f32 {
        ((self.live_quads * QUAD_BYTES) as f64 / self.memory_bytes() as f64) as f32
    }
}



pub fn permute_translucent_prefix(
    prefix: &mut [EncodedQuad],
    current_order: &[u32],
    new_order: &[u32],
    scratch: &mut Vec<EncodedQuad>,
) {
    let n = current_order.len();
    assert_eq!(new_order.len(), n, "order length mismatch");
    assert_eq!(prefix.len(), n, "prefix sized wrong for {n} quads");
    let mut slot_of_quad = vec![u32::MAX; n];
    for (slot, &quad) in current_order.iter().enumerate() {
        let entry = &mut slot_of_quad[quad as usize];
        assert_eq!(*entry, u32::MAX, "current_order is not a permutation");
        *entry = slot as u32;
    }
    scratch.clear();
    for &quad in new_order {
        let slot = std::mem::replace(&mut slot_of_quad[quad as usize], u32::MAX);
        assert_ne!(slot, u32::MAX, "new_order is not a permutation");
        scratch.push(prefix[slot as usize]);
    }
    prefix.copy_from_slice(scratch);
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn addresses_name_block_and_local_quad() {
        let mut arena = TerrainArena::new(512, 1024, 3, |bytes| bytes);
        assert_eq!(arena.block_shift(), 4);
        assert_eq!(arena.memory_bytes(), 512);
        assert_eq!(arena.alloc_quads(7), Some(1));
        assert_eq!(arena.alloc_quads(1), None);
        arena.grow(1024, 1024);
        assert_eq!(arena.alloc_quads(8), Some(8));
        assert!(arena.append_block(1024, Some));
        assert_eq!(arena.alloc_quads(3), Some(16));
        assert_eq!(arena.alloc_quads(2), Some(19));
        assert_eq!(arena.block_of(19), 1);
        assert_eq!(arena.byte_offset_in_block(19), 192);
        assert_eq!(arena.byte_size(19), 128);
        assert!(arena.can_reuse(19, 2) && !arena.can_reuse(19, 3));
        assert_eq!(arena.alloc_quads(17), None);
        assert_eq!(arena.live_quads(), 21);
        assert!(!arena.append_block(1024, |_| None));
    }



    #[test]
    fn frees_wait_for_release() {
        let mut arena = TerrainArena::new(1024, 1024, 2, |_| ());
        let a = arena.alloc_quads(15).unwrap();
        arena.free(a);
        assert_eq!((arena.live_quads(), arena.pending_quads()), (1, 15));
        assert_eq!(arena.alloc_quads(15), None);
        assert_eq!(arena.release_pending(), 1);
        assert_eq!(arena.alloc_quads(15), Some(1));
        assert!(arena.append_block(1024, |_| Some(())));
        assert_eq!(arena.empty_top_blocks(), 1);
        arena.drop_top_block();
        assert_eq!(arena.empty_top_blocks(), 0);
    }



    #[test]
    #[should_panic(expected = "double free")]
    fn double_free_is_refused() {
        let mut arena = TerrainArena::new(1024, 1024, 1, |_| ());
        let a = arena.alloc_quads(2).unwrap();
        arena.free(a);
        arena.free(a);
    }



    #[test]
    fn prefix_follows_the_new_order() {
        let mut prefix = [[20; 16], [0; 16], [10; 16]];
        permute_translucent_prefix(&mut prefix, &[2, 0, 1], &[0, 1, 2], &mut Vec::new());
        assert_eq!(prefix.map(|q| q[0]), [0, 10, 20]);
    }
}
