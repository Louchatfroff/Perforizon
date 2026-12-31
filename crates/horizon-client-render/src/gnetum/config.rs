// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce and the Gnetum contributors
// Translated from https://github.com/decce6/Gnetum
// commit 193b2c07c1760241a13e0a003ac9393e97d8beea:
// src/main/java/me/decce/gnetum/GnetumConfig.java
// src/main/java/me/decce/gnetum/Constants.java
// src/main/java/me/decce/gnetum/util/AnyBooleanValue.java
// src/main/java/me/decce/gnetum/util/TriStateBoolean.java
// src/main/java/me/decce/gnetum/platform/ElementGatherer.java



pub const UNLIMITED_FPS: u32 = 125;
pub const SCREEN_UNLIMITED_FPS: u32 = 65;
pub const MIN_PASSES: u32 = 2;
pub const MAX_PASSES: u32 = 10;



pub const ELEMENTS: [&str; 19] = [
    "crosshair",
    "hotbar",
    "effects",
    "boss_overlay",
    "widgets",
    "vehicle_health",
    "player_health",
    "contextual_info_bar",
    "selected_item_name",
    "spectator_tooltip",
    "sleep_overlay",
    "overlay_message",
    "title",
    "scoreboard_sidebar",
    "subtitle_overlay",
    "message",
    "chat",
    "tab_list",
    "debug_overlay",
];
pub const WIDGETS: usize = 4;
pub const MESSAGE: usize = 15;
pub const DEBUG_OVERLAY: usize = 18;

pub const ELEMENT_LABELS: [&str; ELEMENTS.len()] = [
    "Crosshair",
    "Hotbar",
    "Status Effects",
    "Boss Bars",
    "HUD Widgets",
    "Mount Health",
    "Player Health",
    "Experience and Locator Bar",
    "Held Item Name",
    "Spectator Tooltip",
    "Sleep Overlay",
    "Action Bar",
    "Title Text",
    "Scoreboard",
    "Sound Subtitles",
    "Status Message",
    "Chat Messages",
    "Player List",
    "Debug Overlay (F3)",
];



pub fn element_index(layer: &str) -> Option<usize> {
    let name = layer.strip_prefix("minecraft:").unwrap_or(layer);
    ELEMENTS.iter().position(|element| *element == name)
}



#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnyBooleanValue {
    On,
    #[default]
    Auto,
    Off,
}

impl AnyBooleanValue {
    pub const ALL: [Self; 3] = [Self::Auto, Self::On, Self::Off];

    pub fn name(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Auto => "auto",
            Self::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::On => "On",
            Self::Auto => "Auto",
            Self::Off => "Off",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "on" => Self::On,
            "off" => Self::Off,
            _ => Self::Auto,
        }
    }
}



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriStateBoolean {
    pub value: AnyBooleanValue,
    pub default_value: bool,
}

impl TriStateBoolean {
    pub fn get(self) -> bool {
        match self.value {
            AnyBooleanValue::On => true,
            AnyBooleanValue::Off => false,
            AnyBooleanValue::Auto => self.default_value,
        }
    }
}



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GnetumConfig {
    pub enabled: bool,
    pub auto_disable: bool,
    pub show_hud_fps: bool,
    pub downscale: bool,
    pub fast_fbo_blit: bool,
    pub number_of_passes: u32,
    pub max_fps: u32,
    pub screen_max_fps: u32,
    pub map: [AnyBooleanValue; ELEMENTS.len()],
}

impl Default for GnetumConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_disable: false,
            show_hud_fps: true,
            downscale: false,
            fast_fbo_blit: true,
            number_of_passes: 3,
            max_fps: 60,
            screen_max_fps: 20,
            map: [AnyBooleanValue::Auto; ELEMENTS.len()],
        }
    }
}

impl GnetumConfig {
    pub fn validate(&mut self) {
        self.number_of_passes = self.number_of_passes.clamp(MIN_PASSES, MAX_PASSES);
        self.max_fps = self.max_fps.clamp(1, UNLIMITED_FPS);
        self.screen_max_fps = self.screen_max_fps.clamp(1, SCREEN_UNLIMITED_FPS);
    }

    pub fn get_max_fps(&self, in_screen: bool) -> u32 {
        if self.max_fps <= self.screen_max_fps
            || self.screen_max_fps == SCREEN_UNLIMITED_FPS
            || !in_screen
        {
            self.max_fps
        } else {
            self.screen_max_fps
        }
    }

    pub(super) fn cost_settings(&self) -> Self {
        Self {
            show_hud_fps: true,
            screen_max_fps: 0,
            ..*self
        }
    }



    pub fn parse_key(&mut self, key: &str, value: &str) -> bool {
        let flag = |now: bool| value.parse().unwrap_or(now);
        let number = |now: u32| value.parse().unwrap_or(now);
        match key {
            "gnetum" => self.enabled = flag(self.enabled),
            "gnetumAutoDisable" => self.auto_disable = flag(self.auto_disable),
            "gnetumShowHudFps" => self.show_hud_fps = flag(self.show_hud_fps),
            "gnetumDownscale" => self.downscale = flag(self.downscale),
            "gnetumFastFboBlit" => self.fast_fbo_blit = flag(self.fast_fbo_blit),
            "gnetumNumberOfPasses" => self.number_of_passes = number(self.number_of_passes),
            "gnetumMaxFps" => self.max_fps = number(self.max_fps),
            "gnetumScreenMaxFps" => self.screen_max_fps = number(self.screen_max_fps),
            "gnetumElements" => {
                for (name, state) in value.split(',').filter_map(|part| part.split_once('=')) {
                    if let Some(at) = element_index(name) {
                        self.map[at] = AnyBooleanValue::parse(state);
                    }
                }
            }
            _ => return false,
        }
        self.validate();
        true
    }

    pub fn serialize(&self) -> String {
        let elements: Vec<String> = ELEMENTS
            .iter()
            .zip(self.map)
            .map(|(name, value)| format!("{name}={}", value.name()))
            .collect();
        format!(
            "gnetum:{}\ngnetumAutoDisable:{}\ngnetumShowHudFps:{}\ngnetumDownscale:{}\ngnetumFastFboBlit:{}\ngnetumNumberOfPasses:{}\ngnetumMaxFps:{}\ngnetumScreenMaxFps:{}\ngnetumElements:{}\n",
            self.enabled,
            self.auto_disable,
            self.show_hud_fps,
            self.downscale,
            self.fast_fbo_blit,
            self.number_of_passes,
            self.max_fps,
            self.screen_max_fps,
            elements.join(","),
        )
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_is_read_back() {
        let mut config = GnetumConfig {
            enabled: true,
            number_of_passes: 7,
            max_fps: UNLIMITED_FPS,
            ..Default::default()
        };
        config.map[1] = AnyBooleanValue::Off;
        config.map[DEBUG_OVERLAY] = AnyBooleanValue::On;
        let mut read = GnetumConfig::default();
        for line in config.serialize().lines() {
            let (key, value) = line.split_once(':').unwrap();
            assert!(read.parse_key(key, value), "{key}");
        }
        assert_eq!(read, config);
    }
}
