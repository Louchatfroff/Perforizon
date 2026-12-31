// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2024-2027 lowercasebtw
// Copyright (C) 2024-2027 mixces
// Copyright (C) 2024-2027 Contributors to the project retain their copyright
// https://github.com/Polyfrost/OverflowAnimationsV2 at 82141b6df19f876ba2103ea9fa63b068d44e1b8d
// Translated from OverflowAnimationsNetworking.kt, SetServerFeaturesPayload.kt, ServerFeatures.kt
// and ServerFeatureManager.kt

use super::Game;

const ALL: usize = 0;
const HIDE_ROD_BOBBER: usize = 4;

pub(super) fn is_channel(channel: &str) -> bool {
    matches!(
        channel,
        "overflowanimations:set_server_features" | "animatium:set_server_features"
    )
}

fn has(bits: &[u8], feature: usize) -> bool {
    [ALL, feature]
        .into_iter()
        .any(|bit| bits.get(bit / 8).is_some_and(|b| b >> (bit % 8) & 1 != 0))
}



impl Game<'_> {
    pub(super) fn server_looks_payload(&mut self, bits: &[u8]) {
        if let Some(r) = self.remote.as_mut() {
            r.hides_hooked_bobber = has(bits, HIDE_ROD_BOBBER);
        }
    }

    pub(in crate::game) fn server_hides_bobber(&self) -> bool {
        self.settings.extras.pvp.ported.server_bobber != 0
            && self.remote.as_ref().is_some_and(|r| r.hides_hooked_bobber)
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_is_one_bit_or_all() {
        assert!(has(&[0b1_0000], HIDE_ROD_BOBBER));
        assert!(has(&[1], HIDE_ROD_BOBBER));
        assert!(!has(&[0b1110_1110, 0xFF], HIDE_ROD_BOBBER));
        assert!(!has(&[], HIDE_ROD_BOBBER));
    }
}
