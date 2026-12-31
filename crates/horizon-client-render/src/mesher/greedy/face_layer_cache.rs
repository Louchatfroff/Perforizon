// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/client/GreedyFaceLayerCache.java
// src/client/java/hi/sierra/greedy_meshing/client/GreedySpriteSupport.java (supportsGreedySpriteSizes, generation)
use super::super::{Mesher, OPAQUE_LAYER};
use super::{eligibility, sprite_support};
use horizon_assets::model::Direction as ModelDirection;
use horizon_core::position::BlockPos;
use horizon_world::registry::BlockStateId;



#[derive(Clone, Copy)]
pub(super) struct FaceAppearance {
    pub layer: u16,
    pub tint_index: i32,
}



pub(super) struct StateLayers {
    pub ambient_occlusion: bool,
    pub faces: [smallvec::SmallVec<[FaceAppearance; 2]>; 6],
}



#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Generation {
    pub tables: u64,
    pub merge_oriented_blocks: bool,
    pub ctm_merging: bool,
    pub better_grass: bool,
}



const UNKNOWN: u32 = 0;
const REJECTED: u32 = 1;
const FIRST: u32 = 2;



#[derive(Default)]
pub(super) struct GreedyFaceLayerCache {
    generation: Generation,
    translucent_layers: Vec<bool>,
    verdicts: Vec<u32>,
    layers: Vec<StateLayers>,
}



impl GreedyFaceLayerCache {
    pub fn begin(&mut self, generation: Generation, translucent_layers: &[bool]) {
        if self.generation != generation || self.translucent_layers != translucent_layers {
            self.verdicts.clear();
            self.layers.clear();
            self.generation = generation;
            self.translucent_layers.clear();
            self.translucent_layers
                .extend_from_slice(translucent_layers);
        }
    }

    pub fn supports(&mut self, mesher: &Mesher, id: u32) -> bool {
        let i = id as usize;
        if i >= self.verdicts.len() {
            self.verdicts.resize(i + 1, UNKNOWN);
        }
        if self.verdicts[i] == UNKNOWN {
            self.verdicts[i] = match self.resolve_uncached(mesher, id) {
                Some(layers) => {
                    self.layers.push(layers);
                    self.layers.len() as u32 - 1 + FIRST
                }
                None => REJECTED,
            };
        }
        self.verdicts[i] != REJECTED
    }

    pub fn resolve(&self, id: u32) -> &StateLayers {
        &self.layers[(self.verdicts[id as usize] - FIRST) as usize]
    }

    fn resolve_uncached(&self, mesher: &Mesher, id: u32) -> Option<StateLayers> {
        let state = mesher.assets.registry.state(BlockStateId(id))?;
        let fancy_grass = self.generation.better_grass
            && mesher
                .render
                .better_grass
                .as_ref()
                .is_some_and(|rules| rules.ground(id).is_some());
        if !eligibility::is_greedy_opaque_cube(
            state,
            &mesher.tables.info[id as usize],
            self.generation.merge_oriented_blocks,
            fancy_grass,
        ) {
            return None;
        }
        let catalog = &mesher.render.model_catalog;
        let mut slots: smallvec::SmallVec<[u32; 8]> = smallvec::SmallVec::new();
        catalog
            .model_slots_at_small(BlockStateId(id), BlockPos::new(0, 0, 0), &mut slots)
            .ok()?;
        let models: Vec<_> = slots
            .iter()
            .map(|&slot| catalog.model_by_slot(slot))
            .collect::<Option<_>>()?;
        if !sprite_support::supports_model_sprites(mesher, id, &models, self.generation.ctm_merging)
            || eligibility::has_orientation_property(state)
                && !sprite_support::has_standard_cube_geometry(&models)
        {
            return None;
        }
        Some(StateLayers {
            ambient_occlusion: models.first()?.ambient_occlusion,
            faces: ModelDirection::ALL.map(|face| {
                sprite_support::face_quads(&models, face)
                    .map(|quad| FaceAppearance {
                        layer: quad.layer as u16 | if quad.opaque { OPAQUE_LAYER } else { 0 },
                        tint_index: quad.quad.tint_index,
                    })
                    .collect()
            }),
        })
    }
}
