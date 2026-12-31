// SPDX-License-Identifier: GPL-3.0-only
// Copyright (c) Tektonikal
// Translated from https://github.com/Tektonikal/Tekst
// commit 2a1aa6cf9ec2d9b7fc23d94981b359e10ee255e8:
// src/main/java/tektonikal/tekst/TextCache.java
// src/main/java/tektonikal/tekst/mixin/GuiTextRenderStateMixin.java
use super::super::{
    HudBatch, PreparedGlyph, is_plain_ltr_ascii, prepare_glyphs_ascii, prepare_glyphs_general,
    prepare_glyphs_plain_ascii,
};
use super::Clock;
use super::text_data::TextData;
use crate::fast_hash::{FxHashMap, FxHasher};
use crate::font::Font;
use crate::text::{Style, Text};
use smallvec::SmallVec;
use std::borrow::Cow;
use std::hash::Hasher;

const LIMIT: usize = 8192;
const COPIES: usize = 8;



#[derive(Clone, Copy)]
pub(in crate::hud) enum Source<'a> {
    Plain(&'a str),
    Styled(&'a Text),
}

fn obfuscated_code(text: &str) -> bool {
    !text.is_ascii() && (text.contains("§k") || text.contains("§K"))
}

impl<'a> Source<'a> {
    pub(super) fn is_dynamic(self) -> bool {
        match self {
            Self::Plain(text) => obfuscated_code(text),
            Self::Styled(text) => text.spans.iter().any(|span| {
                span.style.obfuscated == Some(true)
                    || span.style.inline_object.is_some()
                    || obfuscated_code(&span.text)
            }),
        }
    }

    fn is_empty(self) -> bool {
        match self {
            Self::Plain(text) => text.is_empty(),
            Self::Styled(text) => text.spans.iter().all(|span| span.text.is_empty()),
        }
    }

    pub(super) fn text(self) -> Cow<'a, Text> {
        match self {
            Self::Plain(text) if text.contains('§') => Cow::Owned(Text::legacy(text)),
            Self::Plain(text) => Cow::Owned(Text::literal(text)),
            Self::Styled(text) => Cow::Borrowed(text),
        }
    }

    fn hash(self, world: bool) -> u64 {
        let mut hasher = FxHasher::default();
        hasher.write_u8(u8::from(world));
        match self {
            Self::Plain(text) => hasher.write(text.as_bytes()),
            Self::Styled(text) => {
                for span in &text.spans {
                    hasher.write(span.text.as_bytes());
                    hasher.write_u32(span.style.color.map_or(0, |color| color ^ 0xFF00_0000));
                    hasher.write_u8(flags(&span.style));
                }
            }
        }
        hasher.finish()
    }
}

fn flags(style: &Style) -> u8 {
    u8::from(style.is_bold())
        | u8::from(style.is_italic()) << 1
        | u8::from(style.underlined == Some(true)) << 2
        | u8::from(style.strikethrough == Some(true)) << 3
}



struct Look {
    end: usize,
    color: Option<u32>,
    shadow_color: Option<u32>,
    flags: u8,
    font: Option<String>,
}

struct Key {
    text: String,
    looks: SmallVec<[Look; 1]>,
    styled: bool,
    world: bool,
}

impl Key {
    fn new(source: Source<'_>, world: bool) -> Self {
        let mut key = Self {
            text: String::new(),
            looks: SmallVec::new(),
            styled: matches!(source, Source::Styled(_)),
            world,
        };
        match source {
            Source::Plain(text) => key.text.push_str(text),
            Source::Styled(text) => {
                for span in &text.spans {
                    key.text.push_str(&span.text);
                    key.looks.push(Look {
                        end: key.text.len(),
                        color: span.style.color,
                        shadow_color: span.style.shadow_color,
                        flags: flags(&span.style),
                        font: span.style.font.clone(),
                    });
                }
            }
        }
        key
    }

    fn matches(&self, source: Source<'_>, world: bool) -> bool {
        if self.world != world {
            return false;
        }
        match source {
            Source::Plain(text) => !self.styled && self.text == text,
            Source::Styled(text) => {
                let mut from = 0;
                self.styled
                    && self.looks.len() == text.spans.len()
                    && self.looks.iter().zip(&text.spans).all(|(look, span)| {
                        let part = &self.text[from..look.end];
                        from = look.end;
                        part == span.text
                            && look.color == span.style.color
                            && look.shadow_color == span.style.shadow_color
                            && look.flags == flags(&span.style)
                            && look.font == span.style.font
                    })
            }
        }
    }
}



pub(super) struct Order {
    key: Key,
    used: i64,
    frame: u32,
    x: f32,
    y: f32,
    color: u32,
    shadow: bool,
    epoch: u64,
    trusted: bool,
    pub(super) advance: f32,
    pub(super) prepared: Option<TextData>,
}

impl Order {
    pub(super) fn prepare(
        &mut self,
        batch: &mut HudBatch,
        font: &Font,
        source: Source<'_>,
        [x, y]: [f32; 2],
        color: u32,
        shadow: bool,
        clock: &Clock,
        scratch: &mut Vec<PreparedGlyph>,
    ) {
        let epoch = font.epoch();
        let same = self.prepared.is_some()
            && self.x == x
            && self.y == y
            && self.color == color
            && self.shadow == shadow
            && self.epoch == epoch;
        if same && self.trusted {
            return;
        }
        scratch.clear();
        let world = self.key.world;
        let cursor = match source {
            Source::Plain(text) if text.is_ascii() && !crate::lang::bidirectional() => {
                prepare_glyphs_plain_ascii(font, text, x, color, false, scratch)
            }
            _ => {
                let text = source.text();
                if is_plain_ltr_ascii(&text) {
                    prepare_glyphs_ascii(font, &text, x, color, world, false, scratch)
                } else {
                    prepare_glyphs_general(
                        font,
                        &text,
                        x,
                        color,
                        world,
                        false,
                        scratch,
                        &mut batch.inline_profiles,
                    )
                }
            }
        };
        let kept = match &mut self.prepared {
            Some(data) => data.place(scratch, [x, y], color, shadow, same, clock),
            None => {
                self.prepared = Some(TextData::new(scratch, [x, y], color, shadow, clock));
                false
            }
        };
        self.trusted = same && kept;
        self.x = x;
        self.y = y;
        self.color = color;
        self.shadow = shadow;
        self.epoch = epoch;
        self.advance = cursor - x;
    }
}



#[derive(Default)]
pub(super) struct TextCache {
    orders: FxHashMap<u64, Order>,
    language: u64,
    last_sweep: i64,
}

impl TextCache {
    pub(super) fn next_frame(&mut self, clock: &Clock) {
        if clock.frame_nanos - self.last_sweep > 1_000_000_000 {
            let cutoff = self.last_sweep;
            self.orders.retain(|_, order| order.used >= cutoff);
            self.last_sweep = clock.frame_nanos;
        }
    }

    pub(super) fn clear(&mut self) {
        self.orders.clear();
    }

    pub(super) fn visual_order(
        &mut self,
        source: Source<'_>,
        world: bool,
        clock: &Clock,
    ) -> Option<&mut Order> {
        let language = crate::lang::generation();
        if language != self.language {
            self.language = language;
            self.orders.clear();
        }
        if source.is_empty() {
            return None;
        }
        let slot = self.slot(source, world, clock)?;
        let order = self.orders.entry(slot).or_insert_with(|| Order {
            key: Key::new(source, world),
            used: 0,
            frame: 0,
            x: 0.0,
            y: 0.0,
            color: 0,
            shadow: false,
            epoch: 0,
            trusted: false,
            advance: 0.0,
            prepared: None,
        });
        order.used = clock.frame_nanos;
        order.frame = clock.frames;
        Some(order)
    }

    fn slot(&self, source: Source<'_>, world: bool, clock: &Clock) -> Option<u64> {
        let mut slot = source.hash(world);
        for _ in 0..COPIES {
            match self.orders.get(&slot) {
                Some(order) if !order.key.matches(source, world) => return None,
                Some(order) if order.frame != clock.frames => return Some(slot),
                Some(_) => slot = slot.rotate_left(5).wrapping_add(0x9e37_79b9_7f4a_7c15),
                None => return (self.orders.len() < LIMIT).then_some(slot),
            }
        }
        None
    }
}
