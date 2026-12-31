// SPDX-License-Identifier: GPL-3.0-only
// Copyright (c) Tektonikal
// Translated from https://github.com/Tektonikal/Tekst
// commit 2a1aa6cf9ec2d9b7fc23d94981b359e10ee255e8:
// src/main/java/tektonikal/tekst/Tekst.java
// src/main/java/tektonikal/tekst/TextData.java
// src/main/java/tektonikal/tekst/mixin/SetScreenMixin.java
// src/main/java/tektonikal/tekst/mixin/FontManagerMixin.java
use super::{HudAtlas, HudBatch, HudVertex, PreparedGlyph};
use crate::font::Font;
use glyph_baker::GlyphBaker;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;
use text_cache::TextCache;

mod glyph_baker;
mod text_cache;
mod text_data;

pub(super) use text_cache::Source;

const POSED: u8 = 1;
const RECOLOURED: u8 = 2;



struct Clock {
    started: Instant,
    frame_nanos: i64,
    frame_time: i64,
    frames: u32,
    quad_frame: u32,
    quad_nanos: i64,
    quad_budget: i64,
}

impl Clock {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            frame_nanos: 0,
            frame_time: 16_666_667,
            frames: 0,
            quad_frame: 0,
            quad_nanos: 0,
            quad_budget: 1_000_000,
        }
    }

    fn next_frame(&mut self, now: i64) {
        self.frames = self.frames.wrapping_add(1).max(1);
        if self.frame_nanos != 0 {
            self.frame_time += (now - self.frame_nanos - self.frame_time) / 16;
        }
        self.frame_nanos = now;
    }

    fn quad_time_left(&mut self) -> bool {
        if self.quad_frame != self.frames {
            let frames = i64::from(self.frames.wrapping_sub(self.quad_frame));
            self.quad_nanos = (self.quad_nanos - self.quad_budget.saturating_mul(frames)).max(0);
            self.quad_frame = self.frames;
            self.quad_budget = (self.frame_time / 20).clamp(100_000, 1_000_000);
        }
        self.quad_nanos < self.quad_budget
    }

    fn spent(&mut self, start: Instant) {
        self.quad_nanos += start.elapsed().as_nanos() as i64;
    }
}



pub(crate) struct Tekst {
    clock: Clock,
    screen: u64,
    string_quads: bool,
    cache: TextCache,
    baker: GlyphBaker,
    scratch: Vec<PreparedGlyph>,
}

impl Tekst {
    pub(crate) fn reset_textures(&mut self) {
        self.baker.reset_textures();
    }

    pub(crate) fn crowded(&mut self) {
        self.baker.crowded();
    }
}

impl Font {
    pub fn next_text_frame(&self, enabled: bool, string_quads: bool, screen: u64) {
        let mut slot = self.tekst.borrow_mut();
        if !enabled {
            if slot.take().is_some() {
                self.release_quad_rows();
            }
            return;
        }
        let tekst = slot.get_or_insert_with(|| {
            let mut baker = GlyphBaker::default();
            baker.load(self);
            Box::new(Tekst {
                clock: Clock::new(),
                screen,
                string_quads,
                cache: TextCache::default(),
                baker,
                scratch: Vec::new(),
            })
        });
        let now = tekst.clock.started.elapsed().as_nanos() as i64 + 1;
        tekst.clock.next_frame(now);
        if tekst.baker.tick() {
            self.glyphs_moved();
        }
        if tekst.string_quads != string_quads {
            tekst.string_quads = string_quads;
            tekst.baker.clear_quad_pages();
            self.release_quad_rows();
        }
        if tekst.screen != screen {
            tekst.screen = screen;
            tekst.cache.clear();
        }
        tekst.cache.next_frame(&tekst.clock);
    }
}



struct Plain {
    vertices: Vec<HudVertex>,
    altered: AtomicU8,
}

impl Plain {
    fn new(vertices: Vec<HudVertex>) -> Self {
        Self {
            vertices,
            altered: AtomicU8::new(0),
        }
    }
}

pub(super) struct BakedText {
    range: Range<usize>,
    pose: [f32; 2],
    bold: bool,
    loose: bool,
    plain: Arc<Plain>,
}

fn moved(range: &mut Range<usize>, by: impl Fn(usize) -> usize) {
    *range = by(range.start)..by(range.end);
}

impl HudBatch {
    pub(super) fn cached_text(
        &mut self,
        atlas: &HudAtlas,
        source: Source<'_>,
        at: [f32; 2],
        color: u32,
        shadow: bool,
        world: bool,
    ) -> Option<f32> {
        let mut slot = atlas.font.tekst.borrow_mut();
        let Tekst {
            clock,
            string_quads,
            cache,
            baker,
            scratch,
            ..
        } = slot.as_deref_mut()?;
        if source.is_dynamic() {
            return None;
        }
        let order = cache.visual_order(source, world, clock)?;
        order.prepare(self, &atlas.font, source, at, color, shadow, clock, scratch);
        let advance = order.advance;
        let data = order.prepared.as_mut()?;
        data.submit(self, atlas, source, world, *string_quads, clock, baker);
        self.patches.extend(atlas.font.take_patches());
        Some(advance)
    }

    pub fn pose_since(&mut self, start: usize) {
        self.unbake_since(start, POSED);
    }

    pub fn recolour_since(&mut self, start: usize) {
        self.unbake_since(start, RECOLOURED);
    }

    fn unbake_since(&mut self, start: usize, change: u8) {
        let mut at = self.baked_text.len();
        while at > 0 && self.baked_text[at - 1].range.start >= start {
            at -= 1;
            let text = &mut self.baked_text[at];
            if change == POSED && !text.bold {
                text.range = start..start;
                text.loose = true;
                continue;
            }
            let text = self.baked_text.remove(at);
            text.plain.altered.fetch_or(change, Ordering::Relaxed);
            if !text.loose {
                self.replace_text(at, &text);
            }
        }
    }

    fn replace_text(&mut self, next: usize, text: &BakedText) {
        let Range { start, end } = text.range;
        let [dx, dy] = text.pose;
        let plain = text.plain.vertices.iter().map(|v| HudVertex {
            pos: [v.pos[0] + dx, v.pos[1] + dy],
            ..*v
        });
        self.vertices.splice(start..end, plain);
        let new_end = start + text.plain.vertices.len();
        let shift = |v: usize| if v >= end { v - end + new_end } else { v };
        for text in &mut self.baked_text[next..] {
            moved(&mut text.range, shift);
        }
        for (range, _) in &mut self.blends {
            *range = shift(range.start as usize) as u32..shift(range.end as usize) as u32;
        }
        self.blur_at = shift(self.blur_at as usize) as u32;
    }

    pub(super) fn loosen_baked_text(&mut self, start: usize) {
        for text in self.baked_text.iter_mut().rev() {
            if text.range.start < start {
                break;
            }
            text.range = start..start;
            text.loose = true;
        }
    }

    pub(super) fn remove_baked_text(&mut self, removed: &Range<usize>) {
        self.baked_text
            .retain(|text| text.range.end <= removed.start || text.range.start >= removed.end);
        for text in &mut self.baked_text {
            moved(&mut text.range, |v| {
                v.min(removed.start) + v.saturating_sub(removed.end)
            });
        }
    }

    pub(super) fn append_baked_text(&mut self, other: &mut HudBatch) {
        let base = self.vertices.len();
        self.baked_text
            .extend(other.baked_text.drain(..).map(|mut text| {
                moved(&mut text.range, |v| v + base);
                text
            }));
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::Blend;

    fn quad(batch: &mut HudBatch, x: f32) {
        batch.quad(
            [[x, 0.0], [x + 1.0, 0.0], [x + 1.0, 1.0], [x, 1.0]],
            [[0.0; 2]; 4],
            u32::MAX,
        );
    }

    fn batch_with_baked_text(bold: bool) -> (HudBatch, Arc<Plain>) {
        let mut plain = HudBatch::scratch([320, 240]);
        quad(&mut plain, 2.0);
        quad(&mut plain, 3.0);
        let plain = Arc::new(Plain::new(plain.vertices));
        let mut batch = HudBatch::scratch([320, 240]);
        quad(&mut batch, 0.0);
        quad(&mut batch, 2.0);
        batch.baked_text.push(BakedText {
            range: 6..12,
            pose: [10.0, 0.0],
            bold,
            loose: false,
            plain: plain.clone(),
        });
        quad(&mut batch, 5.0);
        batch.blends.push((12..18, Blend::Invert));
        (batch, plain)
    }

    #[test]
    fn a_colour_change_puts_the_glyphs_back() {
        let (mut batch, plain) = batch_with_baked_text(false);
        batch.recolour_since(6);
        assert_eq!(batch.vertices.len(), 24);
        assert_eq!(batch.vertices[6].pos, [12.0, 0.0]);
        assert_eq!(batch.vertices[12].pos, [13.0, 0.0]);
        assert_eq!(batch.blends, [(18..24, Blend::Invert)]);
        assert_eq!(plain.altered.load(Ordering::Relaxed), RECOLOURED);
        assert!(batch.baked_text.is_empty());
    }

    #[test]
    fn a_pose_only_undoes_bold_text() {
        let (mut batch, plain) = batch_with_baked_text(false);
        batch.pose_since(0);
        assert_eq!(batch.vertices.len(), 18);
        assert_eq!(plain.altered.load(Ordering::Relaxed), 0);
        let (mut batch, plain) = batch_with_baked_text(true);
        batch.pose_since(0);
        assert_eq!(batch.vertices.len(), 24);
        assert_eq!(plain.altered.load(Ordering::Relaxed), POSED);
    }

    #[test]
    fn the_budget_is_a_twentieth_of_a_frame() {
        let mut clock = Clock::new();
        clock.next_frame(1);
        assert!(clock.quad_time_left());
        clock.quad_nanos = 2 * clock.quad_budget;
        assert!(!clock.quad_time_left());
        clock.next_frame(16_666_668);
        assert!(!clock.quad_time_left());
        clock.next_frame(33_333_335);
        assert!(clock.quad_time_left());
    }
}
