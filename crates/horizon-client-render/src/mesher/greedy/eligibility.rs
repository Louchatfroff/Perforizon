// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/main/java/hi/sierra/greedy_meshing/GreedyEligibility.java
use super::super::{FluidKind, Info};
use horizon_world::chunk::BlockState;



const ORIENTATION_PROPERTIES: [&str; 3] = ["facing", "axis", "rotation"];



pub(super) fn is_greedy_opaque_cube(
    state: &BlockState,
    info: &Info,
    merge_oriented_blocks: bool,
    fancy_grass: bool,
) -> bool {
    info.model
        && info.fluid.kind() == FluidKind::Empty
        && !info.block_entity
        && info.solid
        && info.full
        && (!has_orientation_property(state) || merge_oriented_blocks)
        && !fancy_grass
}



pub(super) fn has_orientation_property(state: &BlockState) -> bool {
    ORIENTATION_PROPERTIES
        .iter()
        .any(|&name| state.properties.contains_key(name))
}
