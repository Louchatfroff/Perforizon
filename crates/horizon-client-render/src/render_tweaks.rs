// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) Microcontrollers

use crate::{border_render::BorderRenderState, worldborder::BorderStatus};
use horizon_hooks::look::World;

pub fn change_world_border(look: &World, status: BorderStatus, state: &mut BorderRenderState) {
    if state.alpha <= 0.0 {
        return;
    }
    let border = match status {
        BorderStatus::Stationary => look.border_still,
        BorderStatus::Growing => look.border_growing,
        BorderStatus::Shrinking => look.border_shrinking,
    };
    if let Some(argb) = border.colour {
        state.tint = argb & 0x00FF_FFFF;
    }
    if border.opacity != 1.0 {
        state.alpha *= f64::from(border.opacity);
    }
}



pub fn hooked_on_camera(
    look: &World,
    hooked_in: Option<u32>,
    camera: u32,
    first_person: bool,
) -> bool {
    look.hide_hooked_bobber && first_person && hooked_in == Some(camera)
}



pub fn vertex_colour(argb: Option<u32>, vanilla: u32) -> u32 {
    let Some(argb) = argb else {
        return vanilla;
    };
    let [_, r, g, b] = argb.to_be_bytes();
    u32::from_le_bytes([r, g, b, (vanilla >> 24) as u8])
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::pvp::Pvp;

    fn pvp(lines: &[(&str, &str)]) -> World {
        let mut p = Pvp::default();
        for (key, value) in lines {
            assert!(p.parse_line(key, value), "{key}");
        }
        p.look().world
    }

    #[test]
    fn the_border_keeps_vanillas_look_until_a_state_is_changed() {
        let wall = BorderRenderState {
            tint: 0x20A0FF,
            alpha: 0.5,
            ..Default::default()
        };
        let mut state = wall;
        change_world_border(&World::default(), BorderStatus::Stationary, &mut state);
        assert_eq!(state, wall);
        let look = pvp(&[
            ("borderStillColour", "red"),
            ("borderStillOpacity", "50"),
            ("borderGrowingOpacity", "0"),
        ]);
        change_world_border(&look, BorderStatus::Stationary, &mut state);
        assert_eq!((state.tint, state.alpha), (0xFF0000, 0.25));
        let mut state = wall;
        change_world_border(&look, BorderStatus::Growing, &mut state);
        assert_eq!(state.alpha, 0.0);
        let mut state = wall;
        change_world_border(&look, BorderStatus::Shrinking, &mut state);
        assert_eq!(state, wall);
    }

    #[test]
    fn only_a_bobber_on_the_camera_hides_and_only_in_first_person() {
        let look = pvp(&[("hideHookedBobber", "true")]);
        assert!(hooked_on_camera(&look, Some(7), 7, true));
        assert!(!hooked_on_camera(&look, Some(7), 7, false));
        assert!(!hooked_on_camera(&look, Some(8), 7, true));
        assert!(!hooked_on_camera(&look, None, 7, true));
        assert!(!hooked_on_camera(&World::default(), Some(7), 7, true));
    }

    #[test]
    fn a_vertex_colour_keeps_vanillas_opacity() {
        assert_eq!(vertex_colour(None, 0x4C7F_7272), 0x4C7F_7272);
        assert_eq!(vertex_colour(Some(0xFFFF_0000), 0x4C7F_7272), 0x4C00_00FF);
    }
}
