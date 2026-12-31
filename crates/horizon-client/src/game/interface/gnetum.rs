// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce and the Gnetum contributors
// Translated from https://github.com/decce6/Gnetum
// commit 193b2c07c1760241a13e0a003ac9393e97d8beea:
// src/main/java/me/decce/gnetum/Gnetum.java
// src/main/java/me/decce/gnetum/mixins/HudMixin.java
// src/main/java/me/decce/gnetum/mixins/GameRendererMixin.java
use super::{Game, Screen};
use horizon_client::gnetum::auto_disable::Scene;
use horizon_client::gnetum::config::DEBUG_OVERLAY;
use horizon_client::gnetum::{Frame, Gnetum};
use horizon_client::hud::HudBatch;



impl Game<'_> {
    pub(super) fn prepare_gnetum(&mut self, size: [u32; 2], transient_overlay: bool) -> bool {
        let config = self.settings.horizon.gnetum;
        if !config.enabled {
            if self.gnetum.running() {
                self.gnetum = Gnetum::default();
                if let Some(renderer) = &mut self.renderer {
                    renderer.release_gnetum();
                }
            }
            return false;
        }
        self.gnetum.configure(&config);
        let allowed = !transient_overlay
            && self.title.is_none()
            && self.player.is_some()
            && !self.replay.playing()
            && self.screenshot_sequence.is_none()
            && self.export.is_none()
            && self.hud_hooks_quiet();
        let gui = Self::gui_metrics(size, self.settings.gui_scale_inputs());
        let samples = &mut self.gnetum.auto_disable.samples;
        let resized = self
            .renderer
            .as_mut()
            .filter(|renderer| allowed && !renderer.scaled_screenshot_pending())
            .and_then(|renderer| renderer.prepare_gnetum(config.downscale, gui.scale, samples));
        let Some(resized) = resized else {
            self.gnetum.stand_aside();
            return false;
        };
        let frame = Frame {
            scene: Scene {
                in_level: true,
                in_screen: self.screen != Screen::Playing || self.dialog_open(),
                hud_hidden: self.ui.hide_gui,
                visible_toasts: std::mem::take(&mut self.gnetum.visible_toasts),
            },
            pose: [gui.scale, gui.width, gui.height],
            game_time_delta_ticks: self.clock.game_time_delta_ticks(),
            resized,
        };
        self.gnetum.tick(&frame)
    }

    pub(in crate::game) fn gnetum_element<R>(
        &mut self,
        element: usize,
        batch: &mut HudBatch,
        draw: impl FnOnce(&mut Self, &mut HudBatch) -> R,
    ) -> Option<R> {
        if !self.gnetum.active() {
            return Some(draw(self, batch));
        }
        let route = self.gnetum.route(element)?;
        let begin = self.gnetum.begin(route);
        let start = batch.vertices.len();
        let drawn = draw(self, batch);
        self.gnetum.end(element, route, begin, start, batch);
        Some(drawn)
    }

    pub(super) fn finish_gnetum(&mut self, batch: &mut HudBatch, size: [u32; 2]) {
        if !self.gnetum.active() {
            return;
        }
        if self.screen == Screen::Playing
            && !self.dialog_open()
            && self.gnetum.caches(DEBUG_OVERLAY)
        {
            self.gnetum.debug_overlay_drawn = true;
            self.gnetum_element(DEBUG_OVERLAY, batch, |game, batch| {
                game.draw_debug_overlay(batch, size);
            });
        }
        self.gnetum.finish_hud(batch);
    }
}
