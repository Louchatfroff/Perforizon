// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Sierra
// Translated from https://github.com/programmer1o1/GreedyMeshingMod
// commit cd6ef94719056ba0209641182befe743c8b3c6d1:
// src/client/java/hi/sierra/greedy_meshing/client/GreedyRuntimeState.java (isRuntimeGreedyActive)
// src/client/java/hi/sierra/greedy_meshing/client/GreedyMeshingClient.java (greedyMeshing$refreshMergeZone)
use super::IMAGE_REACH;
use crate::section_mask::SectionMask;
use crate::world::World;
use horizon_core::chunk_alias::LevelAlias;



#[derive(Default)]
pub struct MergeZone {
    pub min_distance: u32,
    seen: Option<((i32, i32), u32)>,
}



impl MergeZone {
    pub(super) fn near(
        &self,
        center: (i32, i32),
        alias: &LevelAlias,
        column: (i32, i32),
    ) -> bool {
        self.min_distance > 0
            && distance(center, alias, column) < i64::from(self.min_distance)
    }

    pub(super) fn refresh(
        &mut self,
        center: (i32, i32),
        radius: i32,
        alias: &LevelAlias,
        world: &mut World,
    ) {
        let now = (center, self.min_distance);
        if self.seen == Some(now) {
            return;
        }
        let Some((old, distance_then)) = self.seen.replace(now) else {
            return;
        };
        if self.min_distance == 0 || distance_then != self.min_distance {
            return;
        }
        let reach = self.min_distance as i32 - 1;
        let mask = SectionMask::below(world.layout().sections());
        for (x, z) in [old, center] {
            for dx in -reach..=reach {
                for dz in -reach..=reach {
                    let column = alias.chunk(x + dx, z + dz);
                    if self.near(old, alias, column) != self.near(center, alias, column)
                        && distance(center, alias, column) <= i64::from(radius)
                        && world.chunks.contains_key(&column)
                    {
                        world.dirty_sections.insert_column_mask(column, mask);
                    }
                }
            }
        }
    }
}



fn distance(center: (i32, i32), alias: &LevelAlias, (x, z): (i32, i32)) -> i64 {
    let from_center = |(x, z): (i32, i32)| {
        (i64::from(x) - i64::from(center.0))
            .abs()
            .max((i64::from(z) - i64::from(center.1)).abs())
    };
    let mut nearest = from_center((x, z));
    alias.aliases_near(x, z, IMAGE_REACH, |at| {
        nearest = nearest.min(from_center(at));
    });
    nearest
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::Chunk;
    use horizon_world::registry::BlockStateId;
    use std::sync::Arc;



    #[test]
    fn a_step_dirties_only_the_columns_that_change_side() {
        let mut world = World::new(BlockStateId(0), 0);
        for x in -8..=8 {
            world.chunks.insert((x, 0), Arc::new(Chunk::empty(x, 0)));
        }
        let alias = LevelAlias::NONE;
        let mut zone = MergeZone {
            min_distance: 3,
            ..Default::default()
        };
        assert!(zone.near((0, 0), &alias, (2, 0)));
        assert!(!zone.near((0, 0), &alias, (3, 0)));
        zone.refresh((0, 0), 8, &alias, &mut world);
        assert!(world.dirty_sections.is_empty());
        zone.refresh((1, 0), 8, &alias, &mut world);
        assert_eq!(
            world.dirty_sections.len(),
            2 * world.layout().sections()
        );
        assert!(!world.dirty_sections.column(-2, 0).is_empty());
        assert!(!world.dirty_sections.column(3, 0).is_empty());
    }
}
