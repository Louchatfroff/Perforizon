// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce and the Gnetum contributors
// Translated from https://github.com/decce6/Gnetum
// commit 193b2c07c1760241a13e0a003ac9393e97d8beea:
// src/main/java/me/decce/gnetum/Gnetum.java
// src/main/java/me/decce/gnetum/CachedElement.java
// src/main/java/me/decce/gnetum/Distributor.java
// src/main/java/me/decce/gnetum/Framebuffers.java
// src/main/java/me/decce/gnetum/FpsCounter.java
// src/main/java/me/decce/gnetum/HudDeltaTracker.java
// src/main/java/me/decce/gnetum/mixins/HudMixin.java
// src/main/java/me/decce/gnetum/mixins/GuiRenderStateMixin.java
// src/main/java/me/decce/gnetum/mixins/GameRendererMixin.java
use crate::hud::{Blend, GuiFill, HudBatch};
use smallvec::SmallVec;
use std::ops::Range;
use std::time::Instant;

pub mod auto_disable;
pub mod config;

use auto_disable::{AutoDisable, BLIT, HUD, PASS, Scene};
use config::{
    AnyBooleanValue, DEBUG_OVERLAY, ELEMENTS, GnetumConfig, MAX_PASSES, TriStateBoolean,
    UNLIMITED_FPS,
};



const RECORDED_TIME: usize = 5;

#[derive(Clone, Copy)]
pub struct CachedElement {
    pub enabled: TriStateBoolean,
    pass: u32,
    time: [f64; RECORDED_TIME],
    time_index: usize,
}

impl CachedElement {
    fn new(element: usize) -> Self {
        Self {
            enabled: TriStateBoolean {
                value: AnyBooleanValue::Auto,
                default_value: element != DEBUG_OVERLAY,
            },
            pass: 1,
            time: [0.0; RECORDED_TIME],
            time_index: 0,
        }
    }

    fn next(&mut self) {
        self.time_index += 1;
        if self.time_index >= RECORDED_TIME {
            self.time_index = 0;
        }
    }

    fn end(&mut self, nanos: i64) {
        self.time[self.time_index] = nanos as f64;
        self.next();
    }

    fn should_render(&self, pass: u32) -> bool {
        !self.enabled.get() || pass == self.pass
    }

    fn is_uncached(&self) -> bool {
        !self.enabled.get()
    }
}



mod distributor {
    use super::{CachedElement, ELEMENTS};

    pub(super) fn resolve(elements: &mut [CachedElement; ELEMENTS.len()], count: u32) {
        let mut element_times = [0.0; ELEMENTS.len()];
        let mut total_time = 0.0;
        for (sum, element) in element_times.iter_mut().zip(elements.iter()) {
            *sum = element.time.iter().sum::<f64>();
            total_time += *sum;
        }
        resolve_target(elements, &element_times, total_time / f64::from(count), count);
    }

    fn resolve_target(
        elements: &mut [CachedElement; ELEMENTS.len()],
        element_times: &[f64; ELEMENTS.len()],
        target: f64,
        count: u32,
    ) {
        let mut time = 0.0;
        let mut pass = 1;
        for (element, element_time) in elements.iter_mut().zip(element_times) {
            time += element_time;
            if time >= target && pass < count {
                time %= target;
                pass += 1;
            }
            element.pass = pass;
        }
    }
}



#[derive(Default)]
struct Framebuffers {
    drop_current_frame: bool,
    catch_up_serial_number: u64,
    serial_number: u64,
}

impl Framebuffers {
    fn swap_framebuffers(&mut self) -> bool {
        let swapped = !std::mem::take(&mut self.drop_current_frame);
        self.serial_number += u64::from(swapped);
        swapped
    }

    fn mark_for_catch_up(&mut self) {
        self.catch_up_serial_number = self.serial_number;
    }

    fn needs_catch_up(&self) -> bool {
        self.serial_number - self.catch_up_serial_number <= 1
    }
}



#[derive(Default)]
struct FpsCounter {
    fps: u32,
    frames: u32,
    last_second: i64,
    last_time_nanos: i64,
}

impl FpsCounter {
    fn reset(&mut self, now: i64) {
        *self = Self {
            last_second: now,
            last_time_nanos: now,
            ..Default::default()
        };
    }

    fn tick(&mut self, now: i64) {
        self.frames += 1;
        while now >= self.last_second + 1_000_000_000 {
            self.fps = self.frames;
            self.frames = 0;
            self.last_second += 1_000_000_000;
        }
        self.last_time_nanos = now;
    }

    fn below_max(&self, now: i64, max_fps: u32) -> bool {
        max_fps == UNLIMITED_FPS
            || now >= self.last_time_nanos + 1_000_000_000 / i64::from(max_fps)
    }
}



#[derive(Default)]
struct HudDeltaTracker {
    last_game_time_delta_ticks: f32,
    is_ready: bool,
    len: usize,
    game_time_delta_ticks: [f32; MAX_PASSES as usize + 1],
}

impl HudDeltaTracker {
    fn update(&mut self, game_time_delta_ticks: f32, pass: u32, passes: u32) {
        if self.len != passes as usize + 1 {
            self.reset(passes);
        }
        self.game_time_delta_ticks[pass as usize] += game_time_delta_ticks;
    }

    fn reset(&mut self, passes: u32) {
        let len = passes as usize + 1;
        if self.len == len {
            self.last_game_time_delta_ticks = self.game_time_delta_ticks[..len].iter().sum();
            self.is_ready = true;
        }
        self.len = len;
        self.game_time_delta_ticks = Default::default();
    }
}



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Uncached,
    Cached,
    CatchUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Swap,
    Drop,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    cached: SmallVec<[(Range<u32>, bool); 8]>,
    pub blit: bool,
    pub restart: bool,
    pub finish: Option<Finish>,
    pub fast_fbo_blit: bool,
    pub pass_slot: Option<u8>,
    pub blit_slot: Option<u8>,
    pub hud_slot: Option<u8>,
}

impl Plan {
    fn push(&mut self, range: Range<u32>, shown: bool) {
        if range.is_empty() {
            return;
        }
        match self.cached.last_mut() {
            Some((last, also)) if last.end == range.start && *also == shown => {
                last.end = range.end;
            }
            _ => self.cached.push((range, shown)),
        }
    }

    pub fn back(&self) -> impl Iterator<Item = Range<u32>> + '_ {
        self.cached.iter().map(|(range, _)| range.clone())
    }

    pub fn direct(&self, range: Range<u32>) -> SmallVec<[Range<u32>; 9]> {
        let mut out = SmallVec::new();
        let mut at = range.start;
        for (cached, shown) in &self.cached {
            if *shown || cached.end <= at || cached.start >= range.end {
                continue;
            }
            if cached.start > at {
                out.push(at..cached.start);
            }
            at = cached.end;
        }
        if at < range.end {
            out.push(at..range.end);
        }
        out
    }
}



fn is_blend_incompatible(blend: &Blend) -> bool {
    matches!(
        blend,
        Blend::Invert
            | Blend::Additive
            | Blend::AlphaAdd
            | Blend::AlphaSubtract
            | Blend::Vignette
            | Blend::EndPortal
            | Blend::CitGlint(_)
            | Blend::Region(_)
            | Blend::GuiFill(GuiFill::Invert | GuiFill::Additive, _)
    )
}



pub struct Frame {
    pub scene: Scene,
    pub pose: [f32; 3],
    pub game_time_delta_ticks: f32,
    pub resized: bool,
}

pub struct Gnetum {
    started: Instant,
    config: GnetumConfig,
    pass: u32,
    allowed: bool,
    begun: bool,
    in_cached: bool,
    rendering: bool,
    measuring: bool,
    catching_up: bool,
    cached_nanos: i64,
    elements: [CachedElement; ELEMENTS.len()],
    framebuffers: Framebuffers,
    fps_counter: FpsCounter,
    hud_delta_tracker: HudDeltaTracker,
    pub auto_disable: AutoDisable,
    last_gui_matrix: [f32; 3],
    was_screen_open: bool,
    was_hud_hidden: bool,
    restart: bool,
    plan: Plan,
    pub visible_toasts: bool,
    pub debug_overlay_drawn: bool,
}

impl Default for Gnetum {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            config: GnetumConfig::default(),
            pass: 1,
            allowed: false,
            begun: false,
            in_cached: false,
            rendering: false,
            measuring: false,
            catching_up: false,
            cached_nanos: 0,
            elements: std::array::from_fn(CachedElement::new),
            framebuffers: Framebuffers::default(),
            fps_counter: FpsCounter::default(),
            hud_delta_tracker: HudDeltaTracker::default(),
            auto_disable: AutoDisable::default(),
            last_gui_matrix: [0.0; 3],
            was_screen_open: false,
            was_hud_hidden: false,
            restart: true,
            plan: Plan::default(),
            visible_toasts: false,
            debug_overlay_drawn: false,
        }
    }
}

impl Gnetum {
    fn now(&self) -> i64 {
        self.started.elapsed().as_nanos() as i64
    }

    pub fn running(&self) -> bool {
        self.config.enabled
    }

    pub fn active(&self) -> bool {
        self.rendering || self.measuring
    }

    pub fn caches(&self, element: usize) -> bool {
        self.rendering && !self.elements[element].is_uncached()
    }

    pub fn configure(&mut self, config: &GnetumConfig) {
        if self.config == *config {
            return;
        }
        if !self.config.enabled {
            let now = self.now();
            self.fps_counter.reset(now);
        }
        if self.config.cost_settings() != config.cost_settings() {
            self.auto_disable.reset();
            self.framebuffers.mark_for_catch_up();
        }
        if self.config.number_of_passes != config.number_of_passes {
            self.pass = 0;
        }
        for (element, value) in self.elements.iter_mut().zip(config.map) {
            element.enabled.value = value;
        }
        self.config = *config;
    }

    pub fn stand_aside(&mut self) {
        self.allowed = false;
        self.rendering = false;
        self.measuring = false;
        self.framebuffers.mark_for_catch_up();
    }

    pub fn tick(&mut self, frame: &Frame) -> bool {
        let now = self.now();
        self.auto_disable.tick(now, &self.config, &frame.scene);
        self.hud_delta_tracker.update(
            frame.game_time_delta_ticks,
            self.pass,
            self.config.number_of_passes,
        );
        self.check_for_screen_catch_up(&frame.scene);
        self.check_for_pose_catch_up(frame.pose);
        if frame.resized || self.auto_disable.take_catch_up() {
            self.framebuffers.mark_for_catch_up();
        }
        self.restart |= frame.resized;
        self.allowed = true;
        !self.auto_disable.suppressed()
    }

    pub fn begin_hud(&mut self, hidden: bool) {
        self.begun = true;
        if !self.allowed {
            return;
        }
        self.cached_nanos = 0;
        self.plan = Plan::default();
        self.measuring = !hidden && self.auto_disable.suppressed() && self.auto_disable.begin(HUD);
        self.rendering = !hidden && !self.auto_disable.suppressed();
        if self.rendering && self.pass > 0 {
            self.auto_disable.begin(PASS);
        }
        self.catching_up = self.framebuffers.needs_catch_up();
    }

    fn check_for_screen_catch_up(&mut self, scene: &Scene) {
        if self.was_screen_open != scene.in_screen || self.was_hud_hidden != scene.hud_hidden {
            self.was_screen_open = scene.in_screen;
            self.was_hud_hidden = scene.hud_hidden;
            self.framebuffers.mark_for_catch_up();
        }
    }

    fn check_for_pose_catch_up(&mut self, pose: [f32; 3]) {
        let moved = pose
            .iter()
            .zip(self.last_gui_matrix)
            .any(|(now, last)| (now - last).abs() > 0.01);
        if moved {
            self.last_gui_matrix = pose;
            self.framebuffers.mark_for_catch_up();
        }
    }



    pub fn route(&self, element: usize) -> Option<Route> {
        if !self.rendering {
            return Some(Route::Uncached);
        }
        let cached = &self.elements[element];
        match (cached.is_uncached(), cached.should_render(self.pass)) {
            (true, _) => Some(Route::Uncached),
            (false, true) if self.catching_up => Some(Route::CatchUp),
            (false, true) => Some(Route::Cached),
            (false, false) => self.catching_up.then_some(Route::Uncached),
        }
    }

    pub fn begin(&mut self, route: Route) -> i64 {
        self.in_cached = route == Route::Cached;
        self.now()
    }

    pub fn end(
        &mut self,
        element: usize,
        route: Route,
        begin: i64,
        start: usize,
        batch: &HudBatch,
    ) {
        self.in_cached = false;
        if self.measuring {
            if !self.elements[element].is_uncached() {
                self.cached_nanos += self.now() - begin;
            }
            return;
        }
        let nanos = self.now() - begin;
        if route == Route::Uncached {
            if self.elements[element].is_uncached() {
                self.elements[element].end(nanos);
            }
            return;
        }
        self.elements[element].end(nanos);
        self.cached_nanos += nanos;
        let forced = self.elements[element].enabled.value == AnyBooleanValue::On;
        if !forced
            && batch
                .blends_since(start)
                .any(|(_, blend)| is_blend_incompatible(&blend))
        {
            self.disable_caching_for_element(element);
            return;
        }
        self.plan.push(
            start as u32..batch.vertices.len() as u32,
            route == Route::CatchUp,
        );
    }

    fn disable_caching_for_element(&mut self, element: usize) {
        let enabled = &mut self.elements[element].enabled;
        if enabled.get() && enabled.value == AnyBooleanValue::Auto {
            log::info!(
                "Disabling caching for element {}. Reason: incompatible blending",
                ELEMENTS[element]
            );
            enabled.default_value = false;
            self.framebuffers.drop_current_frame = true;
        }
    }



    fn next_pass(&mut self, now: i64, in_screen: bool) {
        let max_fps = self.config.get_max_fps(in_screen);
        if self.pass == 0 && self.fps_counter.below_max(now, max_fps) {
            self.pass += 1;
            self.finish_all_passes(now);
        } else if self.pass > 0 {
            self.pass += 1;
        }
        if self.pass > self.config.number_of_passes {
            if self.fps_counter.below_max(now, max_fps) {
                self.pass = 1;
                self.finish_all_passes(now);
            } else {
                self.pass = 0;
            }
        }
    }

    fn finish_all_passes(&mut self, now: i64) {
        distributor::resolve(&mut self.elements, self.config.number_of_passes);
        self.plan.finish = Some(if self.framebuffers.swap_framebuffers() {
            self.fps_counter.tick(now);
            self.auto_disable.on_cycle();
            Finish::Swap
        } else {
            Finish::Drop
        });
        self.hud_delta_tracker.reset(self.config.number_of_passes);
    }

    pub fn finish_hud(&mut self, batch: &mut HudBatch) {
        if std::mem::take(&mut self.measuring) {
            self.end_measure(batch);
            return;
        }
        if !std::mem::take(&mut self.rendering) {
            return;
        }
        self.plan.pass_slot = self.auto_disable.end(PASS, self.cached_nanos);
        let now = self.now();
        self.next_pass(now, self.was_screen_open);
        self.plan.blit = !self.catching_up;
        self.plan.restart = std::mem::take(&mut self.restart);
        self.plan.fast_fbo_blit = self.config.fast_fbo_blit;
        if self.plan.blit && self.auto_disable.begin(BLIT) {
            let cpu = self.auto_disable.samples.blit_cpu;
            self.plan.blit_slot = self.auto_disable.end(BLIT, cpu);
        }
        batch.gnetum = Some(std::mem::take(&mut self.plan));
    }

    fn end_measure(&mut self, batch: &mut HudBatch) {
        let hud_slot = self.auto_disable.end(HUD, self.cached_nanos);
        batch.gnetum = hud_slot.is_some().then(|| Plan {
            hud_slot,
            ..Default::default()
        });
    }

    pub fn hud_reused(&mut self, batch: &mut HudBatch) {
        batch.gnetum = None;
        if self.auto_disable.suppressed() && self.auto_disable.begin(HUD) {
            self.cached_nanos = 0;
            self.end_measure(batch);
        }
    }

    pub fn hud_built(&mut self) {
        if !std::mem::take(&mut self.begun) {
            self.stand_aside();
        }
    }

    pub fn frame_ended(&mut self, drawn: bool) {
        self.rendering = false;
        self.measuring = false;
        self.auto_disable.frame_ended(drawn);
        if !drawn {
            self.restart = true;
            self.framebuffers.mark_for_catch_up();
        }
    }

    pub fn game_time_delta_ticks(&self) -> Option<f32> {
        (self.in_cached && self.hud_delta_tracker.is_ready)
            .then_some(self.hud_delta_tracker.last_game_time_delta_ticks)
    }

    pub fn fps_string(&self) -> Option<String> {
        if !self.config.enabled || !self.config.show_hud_fps {
            return None;
        }
        if self.auto_disable.suppressed() {
            return Some("HUD: Gnetum auto-disabled".into());
        }
        let max_fps = match self.config.get_max_fps(self.was_screen_open) {
            UNLIMITED_FPS => "inf".into(),
            max_fps => max_fps.to_string(),
        };
        Some(format!(
            "HUD: {} fps T: {max_fps} ({} passes)",
            self.fps_counter.fps, self.config.number_of_passes
        ))
    }
}



#[cfg(test)]
#[path = "gnetum/tests.rs"]
mod tests;
