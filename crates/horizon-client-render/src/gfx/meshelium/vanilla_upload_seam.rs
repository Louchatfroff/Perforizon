// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/terrain/host/VanillaUploadSeam.java

use crate::gfx::{Renderer, SectionKey};
use crate::mesher::SectionMesh;



#[derive(Default)]
pub struct VanillaUploadSeam {
    setting: bool,
    armed: bool,
    pending_rebuild: bool,
    suppressed_sections: u64,
}



impl VanillaUploadSeam {
    pub fn armed(&self) -> bool {
        self.armed
    }



    pub fn holds_terrain(&self) -> bool {
        self.suppressed_sections > 0
    }



    fn idle(&self) -> bool {
        !self.setting && !self.pending_rebuild && !self.holds_terrain()
    }



    pub fn arm_for_new_world(&mut self, setting: bool) {
        self.setting = setting;
        self.armed = setting;
    }



    fn on_setting_changed(&mut self, setting: bool) {
        if setting == self.setting {
            return;
        }
        self.setting = setting;
        self.armed = setting;
        if setting {
            self.pending_rebuild = true;
        } else {
            self.demote("the setting was turned off");
        }
    }



    pub fn note_suppressed(&mut self) {
        self.suppressed_sections += 1;
    }



    pub fn demote(&mut self, reason: &str) {
        if !self.holds_terrain() || self.pending_rebuild {
            return;
        }
        self.armed = false;
        self.pending_rebuild = true;
        log::info!(
            "Horizon: terrain keeps its second copy again ({reason}); \
             {} sections had one copy, every section is meshed again",
            self.suppressed_sections
        );
    }



    fn consume_rebuild_request(&mut self) -> bool {
        std::mem::take(&mut self.pending_rebuild)
    }



    pub fn reset_for_world(&mut self) {
        self.pending_rebuild = false;
        self.suppressed_sections = 0;
    }
}



impl Renderer {
    pub fn arm_upload_seam(&mut self) {
        if let Some(terrain) = &mut self.mesh_terrain {
            terrain
                .seam
                .arm_for_new_world(super::options().single_upload);
        }
    }



    pub(in crate::gfx) fn follow_upload_seam(&mut self) {
        let setting = super::options().single_upload;
        let Some(terrain) = &self.mesh_terrain else {
            return;
        };
        if self.world_held || (!setting && terrain.seam.idle()) {
            return;
        }
        let reader = self.vanilla_terrain_reader();
        let Some(terrain) = &mut self.mesh_terrain else {
            return;
        };
        terrain.seam.on_setting_changed(setting);
        if let Some(reader) = reader {
            terrain.seam.demote(reader);
        }
        let useful = reader.is_none() || terrain.seam.holds_terrain();
        if terrain.seam.consume_rebuild_request() && useful && !self.sections.is_empty() {
            self.sections_dropped = true;
            self.clear_sections(self.layout);
        }
    }



    pub(in crate::gfx) fn suppresses_upload(&self, key: SectionKey, mesh: &SectionMesh) -> bool {
        self.mesh_terrain
            .as_ref()
            .is_some_and(|terrain| terrain.seam.armed())
            && !mesh.solid.is_empty()
            && mesh.meshelium_mesh.is_some()
            && (0..self.layout.sections() as i32).contains(&key.1)
            && self.vanilla_terrain_reader().is_none()
    }



    fn vanilla_terrain_reader(&self) -> Option<&'static str> {
        let readers = [
            (
                self.pack_post.as_ref().is_some_and(|p| p.1.is_some()) || self.external.is_some(),
                "a shader pack reads it",
            ),
            (self.ray_scene.is_some(), "ray tracing reads it"),
            (self.visbuf.is_some(), "the visibility buffer reads it"),
            (self.terrain_looks, "terrain materials read it"),
            (self.msaa.wanted(), "antialiasing draws it"),
            (
                self.world_views.sections.any_view() || self.cube.busy(),
                "a world view draws it",
            ),
        ];
        readers
            .into_iter()
            .find_map(|(reads, reason)| reads.then_some(reason))
    }
}



#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    fn a_demotion_asks_for_one_rebuild_and_holds_until_the_next_world() {
        let mut seam = VanillaUploadSeam::default();
        assert!(seam.idle());
        seam.arm_for_new_world(true);
        seam.demote("nothing suppressed yet");
        assert!(seam.armed() && !seam.consume_rebuild_request());

        seam.note_suppressed();
        seam.demote("reader");
        assert!(!seam.armed() && seam.consume_rebuild_request());
        seam.reset_for_world();
        seam.on_setting_changed(true);
        assert!(!seam.armed() && !seam.consume_rebuild_request());

        seam.arm_for_new_world(true);
        assert!(seam.armed());
        seam.note_suppressed();
        seam.on_setting_changed(false);
        assert!(!seam.armed() && !seam.idle() && seam.consume_rebuild_request());
        seam.reset_for_world();
        assert!(seam.idle());
        seam.on_setting_changed(true);
        assert!(seam.armed() && seam.consume_rebuild_request());
    }
}
