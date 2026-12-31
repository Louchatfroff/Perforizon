// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (c) decce and the Gnetum contributors
// Translated from https://github.com/decce6/Gnetum
// commit 193b2c07c1760241a13e0a003ac9393e97d8beea:
// src/main/java/me/decce/gnetum/AutoDisable.java
// src/main/java/me/decce/gnetum/GpuTimer.java
use super::config::{GnetumConfig, UNLIMITED_FPS};



pub const PASS: usize = 0;
pub const BLIT: usize = 1;
pub const HUD: usize = 2;

const WINDOW_NANOS: i64 = 1_000_000_000;
const MIN_CYCLES: u32 = 5;
const AGREEING_WINDOWS: u32 = 3;
const MARGIN_NANOS: f64 = 20_000.0;
const MAX_INVALID_GPU_WINDOWS: u32 = 10;

const WRITING: i64 = -1;
const ABANDONED: i64 = -2;
pub const PAIRS: usize = 128;
const SLOTS: usize = PAIRS;
const MAX_ELAPSED_NANOS: f64 = 250_000_000.0;



pub struct GpuSamples {
    pub supported: bool,
    disabled: bool,
    elapsed: [Option<i64>; PAIRS],
    pub blit_cpu: i64,
}

impl Default for GpuSamples {
    fn default() -> Self {
        Self {
            supported: false,
            disabled: false,
            elapsed: [None; PAIRS],
            blit_cpu: 0,
        }
    }
}

impl GpuSamples {
    fn supported(&self) -> bool {
        self.supported && !self.disabled
    }

    pub fn store(&mut self, pair: usize, nanos: f64) {
        self.elapsed[pair] = Some(if (0.0..=MAX_ELAPSED_NANOS).contains(&nanos) {
            nanos as i64
        } else {
            -1
        });
    }

    fn read(&self, first_pair: usize, count: usize) -> usize {
        self.elapsed[first_pair..first_pair + count]
            .iter()
            .take_while(|sample| sample.is_some())
            .count()
    }

    fn elapsed(&self, pair: usize) -> i64 {
        self.elapsed[pair].unwrap_or(-1)
    }

    fn available(&self, pair: usize) -> bool {
        self.elapsed[pair].is_some()
    }
}



pub struct Scene {
    pub in_level: bool,
    pub in_screen: bool,
    pub hud_hidden: bool,
    pub visible_toasts: bool,
}



pub struct AutoDisable {
    pub samples: GpuSamples,
    slot_kind: [usize; SLOTS],
    slot_epoch: [u32; SLOTS],
    slot_cpu: [i64; SLOTS],
    slot_written: [bool; SLOTS],
    head: usize,
    tail: usize,
    span_slot: [Option<usize>; 3],
    span_active: [bool; 3],
    frame_slots: [Option<usize>; 3],
    cost: [i64; 3],
    epoch: u32,
    window_start: Option<i64>,
    window_end: Option<i64>,
    frames: u32,
    cycles: u32,
    votes: u32,
    window_dirty: bool,
    invalid_gpu: bool,
    invalid_gpu_windows: u32,
    warming_up: bool,
    suppressed: bool,
    calibrating: bool,
    cycle_cost: f64,
    blit_cost: f64,
    hud_offset: f64,
    catch_up: bool,
}

impl Default for AutoDisable {
    fn default() -> Self {
        Self {
            samples: GpuSamples::default(),
            slot_kind: [PASS; SLOTS],
            slot_epoch: [0; SLOTS],
            slot_cpu: [0; SLOTS],
            slot_written: [false; SLOTS],
            head: 0,
            tail: 0,
            span_slot: [None; 3],
            span_active: [false; 3],
            frame_slots: [None; 3],
            cost: [0; 3],
            epoch: 0,
            window_start: None,
            window_end: None,
            frames: 0,
            cycles: 0,
            votes: 0,
            window_dirty: false,
            invalid_gpu: false,
            invalid_gpu_windows: 0,
            warming_up: false,
            suppressed: false,
            calibrating: false,
            cycle_cost: 0.0,
            blit_cost: 0.0,
            hud_offset: 0.0,
            catch_up: false,
        }
    }
}

impl AutoDisable {
    pub fn suppressed(&self) -> bool {
        self.suppressed
    }

    pub fn take_catch_up(&mut self) -> bool {
        std::mem::take(&mut self.catch_up)
    }

    pub fn reset(&mut self) {
        for kind in 0..self.span_active.len() {
            self.abandon(kind);
            self.span_active[kind] = false;
        }
        self.window_start = None;
        self.epoch = self.epoch.wrapping_add(1);
        self.votes = 0;
        self.set_suppressed(false);
    }

    pub fn begin(&mut self, kind: usize) -> bool {
        if !self.should_measure(kind) {
            return false;
        }
        let slot = self.allocate_slot();
        self.span_active[kind] = true;
        self.span_slot[kind] = slot;
        true
    }

    fn abandon(&mut self, kind: usize) {
        if self.span_active[kind]
            && let Some(slot) = self.span_slot[kind]
        {
            self.slot_cpu[slot] = ABANDONED;
        }
    }

    pub fn end(&mut self, kind: usize, cpu: i64) -> Option<u8> {
        if !self.span_active[kind] {
            return None;
        }
        self.span_active[kind] = false;
        let slot = self.span_slot[kind].take();
        match slot {
            Some(slot) => {
                self.slot_written[slot] = true;
                self.slot_kind[slot] = kind;
                self.slot_epoch[slot] = self.epoch;
                self.slot_cpu[slot] = cpu;
                self.frame_slots[kind] = Some(slot);
                Some(slot as u8)
            }
            None => {
                if self.samples.supported() {
                    self.window_dirty = true;
                    self.invalid_gpu = true;
                }
                self.cost[kind] += cpu;
                None
            }
        }
    }

    pub fn frame_ended(&mut self, drawn: bool) {
        for slot in &mut self.frame_slots {
            if let Some(slot) = slot.take()
                && !drawn
            {
                self.slot_cpu[slot] = ABANDONED;
                self.slot_written[slot] = false;
                self.window_dirty = true;
            }
        }
    }

    pub fn on_cycle(&mut self) {
        if self.window_end.is_none() {
            self.cycles += 1;
        }
    }

    pub fn tick(&mut self, now: i64, config: &GnetumConfig, scene: &Scene) {
        if self.suppressed && !config.auto_disable {
            self.set_suppressed(false);
        }
        if !config.enabled
            || !config.auto_disable
            || !scene.in_level
            || scene.in_screen
            || scene.hud_hidden
        {
            self.window_start = None;
            self.votes = 0;
            return;
        }
        let Some(window_start) = self.window_start else {
            self.start_window(now);
            self.epoch = self.epoch.wrapping_add(1);
            self.warming_up = true;
            return;
        };
        let window_end = match self.window_end {
            Some(end) => end,
            None => {
                self.frames += 1;
                self.window_dirty |= scene.visible_toasts;
                if now - window_start < WINDOW_NANOS {
                    return;
                }
                self.window_end = Some(now);
                now
            }
        };
        self.poll();
        if self.tail != self.head {
            if now - window_end < WINDOW_NANOS {
                return;
            }
            self.epoch = self.epoch.wrapping_add(1);
            self.window_dirty = true;
            self.invalid_gpu = true;
        }
        if !self.invalid_gpu {
            self.invalid_gpu_windows = 0;
        } else {
            self.invalid_gpu_windows += 1;
        }
        if self.invalid_gpu && self.invalid_gpu_windows == MAX_INVALID_GPU_WINDOWS {
            log::warn!(
                "GPU timer keeps returning invalid or late samples, measuring CPU time only"
            );
            self.samples.disabled = true;
            self.tail = self.head;
            self.switch_mode(false);
        } else {
            self.evaluate(window_end - window_start, config, scene.in_screen);
        }
        self.start_window(now);
    }

    fn should_measure(&mut self, kind: usize) -> bool {
        if self.window_start.is_none()
            || self.window_end.is_some()
            || self.suppressed != (kind == HUD)
        {
            return false;
        }
        self.abandon(kind);
        true
    }

    fn allocate_slot(&mut self) -> Option<usize> {
        if !self.samples.supported() {
            return None;
        }
        if (self.head + 1) % SLOTS == self.tail {
            self.poll();
            if (self.head + 1) % SLOTS == self.tail {
                return None;
            }
        }
        let slot = self.head;
        self.head = (self.head + 1) % SLOTS;
        self.slot_cpu[slot] = WRITING;
        self.slot_written[slot] = false;
        self.samples.elapsed[slot] = None;
        Some(slot)
    }

    fn poll(&mut self) {
        while self.tail != self.head {
            let cpu = self.slot_cpu[self.tail];
            if cpu == WRITING {
                return;
            }
            if cpu == ABANDONED {
                if self.slot_written[self.tail] && !self.samples.available(self.tail) {
                    return;
                }
                self.tail = (self.tail + 1) % SLOTS;
                continue;
            }
            let limit = if self.head > self.tail {
                self.head
            } else {
                SLOTS
            };
            let mut run = 1;
            while self.tail + run < limit && self.slot_cpu[self.tail + run] >= 0 {
                run += 1;
            }
            let ready = self.samples.read(self.tail, run);
            for slot in self.tail..self.tail + ready {
                if self.slot_epoch[slot] == self.epoch {
                    let gpu = self.samples.elapsed(slot);
                    if gpu < 0 {
                        self.window_dirty = true;
                        self.invalid_gpu = true;
                    }
                    self.cost[self.slot_kind[slot]] += self.slot_cpu[slot].max(gpu);
                }
            }
            self.tail = (self.tail + ready) % SLOTS;
            if ready < run {
                return;
            }
        }
    }

    fn start_window(&mut self, now: i64) {
        self.window_start = Some(now);
        self.window_end = None;
        self.frames = 0;
        self.cycles = 0;
        self.window_dirty = false;
        self.invalid_gpu = false;
        self.cost = [0; 3];
    }

    fn evaluate(&mut self, elapsed_nanos: i64, config: &GnetumConfig, in_screen: bool) {
        if self.warming_up {
            self.warming_up = false;
            return;
        }
        if self.frames == 0 || self.window_dirty {
            return;
        }
        let frames = f64::from(self.frames);
        if !self.suppressed {
            if self.cycles < MIN_CYCLES {
                self.votes = 0;
                return;
            }
            self.cycle_cost = self.cost[PASS] as f64 / f64::from(self.cycles);
            let cycle_ratio = f64::from(self.cycles) / frames;
            self.blit_cost = self.cost[BLIT] as f64 / frames;
            let saving = self.cycle_cost * (1.0 - cycle_ratio) - self.blit_cost;
            if self.vote(saving < -MARGIN_NANOS) {
                log::info!(
                    "Disabling Gnetum: HUD costs {} us per frame without it, {} us with it",
                    micros(self.cycle_cost),
                    micros(self.cycle_cost * cycle_ratio + self.blit_cost)
                );
                self.calibrating = true;
                self.switch_mode(true);
            }
        } else {
            let hud = self.cost[HUD] as f64 / frames;
            if self.calibrating {
                self.calibrating = false;
                self.hud_offset = self.cycle_cost - hud;
                return;
            }
            let expected = (hud + self.hud_offset).max(0.0);
            let cycle_ratio = self.estimate_cycle_ratio(elapsed_nanos, config, in_screen);
            let saving = expected * (1.0 - cycle_ratio) - self.blit_cost;
            if self.vote(saving > MARGIN_NANOS) {
                log::info!(
                    "Enabling Gnetum: HUD costs {} us per frame without it, about {} us with it",
                    micros(expected),
                    micros(expected * cycle_ratio + self.blit_cost)
                );
                self.switch_mode(false);
            }
        }
    }

    fn estimate_cycle_ratio(
        &self,
        elapsed_nanos: i64,
        config: &GnetumConfig,
        in_screen: bool,
    ) -> f64 {
        let ratio = 1.0 / f64::from(config.number_of_passes);
        let max_fps = config.get_max_fps(in_screen);
        if max_fps == UNLIMITED_FPS {
            return ratio;
        }
        ratio.min(f64::from(max_fps) * (elapsed_nanos as f64 / 1e9) / f64::from(self.frames))
    }

    fn vote(&mut self, wants_switch: bool) -> bool {
        self.votes = if wants_switch { self.votes + 1 } else { 0 };
        self.votes >= AGREEING_WINDOWS
    }

    fn switch_mode(&mut self, suppress: bool) {
        self.votes = 0;
        self.epoch = self.epoch.wrapping_add(1);
        self.warming_up = true;
        self.set_suppressed(suppress);
    }

    fn set_suppressed(&mut self, value: bool) {
        self.catch_up |= self.suppressed && !value;
        self.suppressed = value;
    }
}

fn micros(nanos: f64) -> i64 {
    (nanos / 1000.0).round() as i64
}



#[cfg(test)]
mod tests {
    use super::*;

    const SCENE: Scene = Scene {
        in_level: true,
        in_screen: false,
        hud_hidden: false,
        visible_toasts: false,
    };

    fn run(auto: &mut AutoDisable, config: &GnetumConfig, now: &mut i64, pass: i64, blit: i64) {
        for frame in 0..200 {
            auto.tick(*now, config, &SCENE);
            if auto.suppressed() {
                if auto.begin(HUD) {
                    auto.end(HUD, pass);
                }
            } else {
                if auto.begin(PASS) {
                    auto.end(PASS, pass / 3);
                }
                if auto.begin(BLIT) {
                    auto.end(BLIT, blit);
                }
                if frame % 3 == 2 {
                    auto.on_cycle();
                }
            }
            *now += 10_000_000;
        }
    }

    #[test]
    fn a_blit_dearer_than_the_hud_turns_it_off_and_a_heavier_hud_turns_it_on() {
        let config = GnetumConfig {
            enabled: true,
            auto_disable: true,
            ..Default::default()
        };
        let mut auto = AutoDisable::default();
        let mut now = 0;
        for _ in 0..4 {
            run(&mut auto, &config, &mut now, 30_000, 200_000);
        }
        assert!(auto.suppressed());
        auto.take_catch_up();
        for _ in 0..4 {
            run(&mut auto, &config, &mut now, 3_000_000, 200_000);
        }
        assert!(!auto.suppressed() && auto.take_catch_up());
    }

    #[test]
    fn a_dear_hud_keeps_it_on() {
        let config = GnetumConfig {
            enabled: true,
            auto_disable: true,
            ..Default::default()
        };
        let mut auto = AutoDisable::default();
        let mut now = 0;
        for _ in 0..5 {
            run(&mut auto, &config, &mut now, 900_000, 20_000);
        }
        assert!(!auto.suppressed());
    }
}
