// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/client/GreedyVanillaWorkState.java
// src/client/java/hi/sierra/greedy_meshing/client/GreedySpriteSupport.java (ctmExcludesMerging)
// src/client/java/hi/sierra/greedy_meshing/mixin/client/SectionCompilerMixin.java (the capture of eligible blocks)
mod eligibility;
mod face_layer_cache;
mod face_visibility;
mod greedy_mesher;
mod lighting;
pub(crate) mod record;
mod section_compiler;
mod sprite_support;
#[cfg(test)]
mod tests;



use super::{Mesher, Padded, SectionMesh, Tints};
use crate::models::catalog::QuadShape;
use face_layer_cache::{Generation, GreedyFaceLayerCache};
use greedy_mesher::{BinarySweepState, FaceMask, GreedyQuad, index};
use horizon_assets::model::Direction as ModelDirection;
use std::sync::atomic::{AtomicBool, Ordering};



static AGGRESSIVE_GREEDY: AtomicBool = AtomicBool::new(false);
static MERGE_ORIENTED_BLOCKS: AtomicBool = AtomicBool::new(false);
static CTM_MERGING: AtomicBool = AtomicBool::new(false);



pub fn set_aggressive_greedy(on: bool) {
    AGGRESSIVE_GREEDY.store(on, Ordering::Relaxed);
}



pub fn aggressive_greedy() -> bool {
    AGGRESSIVE_GREEDY.load(Ordering::Relaxed)
}



pub fn set_merge_oriented_blocks(on: bool) {
    MERGE_ORIENTED_BLOCKS.store(on, Ordering::Relaxed);
}



pub fn merge_oriented_blocks() -> bool {
    MERGE_ORIENTED_BLOCKS.load(Ordering::Relaxed)
}



pub fn ctm_excludes_merging(merge_ctm_blocks: bool, min_mesh_distance: u32) -> bool {
    !merge_ctm_blocks && min_mesh_distance == 0
}



pub fn set_ctm_merging(on: bool) {
    CTM_MERGING.store(on, Ordering::Relaxed);
}



pub fn ctm_merging() -> bool {
    CTM_MERGING.load(Ordering::Relaxed)
}



pub(super) struct GreedyWorkState {
    section_states: Vec<u32>,
    eligible_indices: Vec<u16>,
    visible_faces: [FaceMask; 6],
    face_merge_keys: [Vec<u32>; 6],
    sweep: Box<BinarySweepState>,
    merged: Vec<GreedyQuad>,
    layers: GreedyFaceLayerCache,
    shapes: [QuadShape; 6],
}



impl Default for GreedyWorkState {
    fn default() -> Self {
        Self {
            section_states: vec![0; 4096],
            eligible_indices: Vec::new(),
            visible_faces: [FaceMask::EMPTY; 6],
            face_merge_keys: std::array::from_fn(|_| vec![0; 4096]),
            sweep: Box::default(),
            merged: Vec::new(),
            layers: GreedyFaceLayerCache::default(),
            shapes: ModelDirection::ALL.map(|face| {
                let corners = section_compiler::fill_corners(face, [0; 3], 1, 1);
                QuadShape::new(&corners.map(|p| p.map(|c| c as f32)), face)
            }),
        }
    }
}



impl GreedyWorkState {
    pub fn begin(&mut self, mesher: &Mesher, better_grass: bool) {
        self.layers.begin(
            Generation {
                tables: mesher.tables.generation,
                merge_oriented_blocks: merge_oriented_blocks(),
                ctm_merging: ctm_merging(),
                better_grass,
            },
            mesher.translucent_layers,
        );
    }

    pub fn take_eligible(&mut self, mesher: &Mesher, [x, y, z]: [i32; 3], id: u32) -> bool {
        if !self.layers.supports(mesher, id) {
            return false;
        }
        let idx = index(x as usize, y as usize, z as usize);
        self.section_states[idx] = id;
        self.eligible_indices.push(idx as u16);
        true
    }

    pub fn emit_greedy_quads(
        &mut self,
        mesher: &mut Mesher,
        pad: &Padded,
        tints: &mut Tints,
        out: &mut SectionMesh,
    ) {
        if self.eligible_indices.is_empty() {
            return;
        }
        let aggressive = aggressive_greedy();
        face_visibility::populate(
            mesher.tables,
            &mut mesher.visibility,
            pad,
            &self.section_states,
            &mut self.visible_faces,
            &mut self.face_merge_keys,
            &self.eligible_indices,
            aggressive,
        );
        greedy_mesher::binary_keyed_sweep(
            &self.section_states,
            &self.visible_faces,
            &self.face_merge_keys,
            &mut self.sweep,
            &mut self.merged,
        );
        section_compiler::emit_greedy_quads(
            mesher,
            pad,
            tints,
            out,
            &self.layers,
            &self.shapes,
            &self.visible_faces,
            &self.merged,
            aggressive,
        );
        for &idx in &self.eligible_indices {
            self.section_states[usize::from(idx)] = 0;
        }
        self.eligible_indices.clear();
    }
}
