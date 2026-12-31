use super::*;
use horizon_client::{event_thread, gfx::frame_warp::LateLook, mouse::degrees_per_count};

impl Game<'_> {
    pub(super) fn late_look(&self) -> Option<LateLook> {
        if !self.settings.horizon.frame_warp || !self.mouse_alone_turns_the_camera() {
            return None;
        }
        let look = self.look_options();
        let turn = degrees_per_count(look) * self.zoom_turn_scale();
        let sign = |inverted: bool| if inverted { -1.0 } else { 1.0 };
        let yaw_scale = if look.scoping { look.yaw_scale } else { 1.0 };
        Some(LateLook {
            pending: event_thread::pending_motion,
            motion_scale: self.device_motion_scale(),
            degrees: (
                turn * yaw_scale * sign(look.invert_x),
                turn * sign(look.invert_y),
            ),
            measured: self.settings.horizon.latency_hud,
        })
    }

    fn mouse_alone_turns_the_camera(&self) -> bool {
        let playing = self.screen == Screen::Playing
            && self.title.is_none()
            && self.player.is_some()
            && !self.screen_over_playing()
            && !self.remote_screen_up()
            && !self.reload_overlay_shown()
            && !self.loading_overlay_preview_active();
        let mouse = (cfg!(windows) || event_thread::active())
            && self.captured
            && self.focused
            && self.keyboard_mouse
            && !self.unclaimed_window
            && !self.pad_radial_captures()
            && !self.smooth_camera
            && !mod_api::__private::listened(mod_api::HookId::CalculatePlayerTurn)
            && !mod_api::__private::listened(mod_api::HookId::PlayerTurn);
        let camera = self.camera_type.is_first_person()
            && self.posed_rotation.is_none()
            && self.posed_roll == 0.0
            && self.control_camera.is_none()
            && self.sleeping.is_none()
            && !self.replay.playing()
            && !self
                .riding
                .is_some_and(|id| self.boats.iter().any(|boat| boat.id == id));
        let window = !self.options.offscreen
            && !self.options.paced_by_split
            && !self.has_split_players()
            && !self.scripted_run();
        playing && mouse && camera && window
    }

    pub(super) fn apply_shown_look(&mut self) {
        let Some(shown) = self.renderer.as_mut().and_then(|r| r.take_shown_look()) else {
            return;
        };
        if let Some(rest) = self.mouse.hold_back_all_but(shown) {
            self.apply_mouse_look();
            self.mouse.add_motion(rest.0, rest.1);
        }
    }
}
