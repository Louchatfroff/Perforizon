// SPDX-License-Identifier: GPL-3.0-only
// Copyright (c) Tektonikal
// Translated from https://github.com/Tektonikal/Tekst
// commit 2a1aa6cf9ec2d9b7fc23d94981b359e10ee255e8:
// src/main/java/tektonikal/tekst/GlyphBaker.java
// src/main/java/tektonikal/tekst/mixin/BitmapGlyphMixin.java
// src/main/java/tektonikal/tekst/mixin/BakedSheetGlyphMixin.java
// src/main/java/tektonikal/tekst/mixin/FontSetMixin.java
use super::{
    BitmapGlyph, DEFAULT, Font, Glyph, Patch, Provider, StripCache, glyph_rect, next_generation,
};
use crate::fast_hash::FxHashMap;
use crate::hud::Rect;
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) const QUAD_ROWS: u32 = 256;



pub(crate) struct ImagePixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<[u8; 4]>,
    pub binary_alpha: bool,
    pub white: bool,
    pub used_width: u32,
}

impl ImagePixels {
    pub(crate) fn new(width: u32, height: u32, data: Vec<[u8; 4]>) -> Self {
        let binary_alpha = data.iter().all(|pixel| matches!(pixel[3], 0 | 255));
        let white = data
            .iter()
            .all(|pixel| pixel[3] == 0 || pixel[..3] == [255; 3]);
        let used_width = (0..width)
            .rev()
            .find(|x| (0..height).any(|y| data[(y * width + x) as usize][3] != 0))
            .map_or(0, |x| x + 1);
        Self {
            width,
            height,
            data,
            binary_alpha,
            white,
            used_width,
        }
    }

    pub(crate) fn rgba(&self, x: u32, y: u32) -> [u8; 4] {
        self.data[(y * self.width + x) as usize]
    }
}



#[derive(Default)]
pub(crate) struct GlyphSources {
    ids: Vec<String>,
    sets: Vec<Option<Vec<Provider>>>,
    strips: StripCache,
    pixels: FxHashMap<(u16, char), Option<(Glyph, Arc<ImagePixels>)>>,
}

impl GlyphSources {
    pub(crate) fn font(&mut self, id: Option<&str>) -> u16 {
        let id = id.unwrap_or(DEFAULT);
        let at = self.ids.iter().position(|known| known == id);
        at.unwrap_or_else(|| {
            self.ids.push(id.to_owned());
            self.sets.push(None);
            self.ids.len() - 1
        }) as u16
    }

    pub(crate) fn load(&mut self, font: &Font, set: u16) {
        let slot = &mut self.sets[set as usize];
        if slot.is_none() {
            *slot = Some(font.load_providers(&self.ids[set as usize], &HashMap::new(), &[]));
        }
    }

    pub(crate) fn forget(&mut self) {
        self.pixels.clear();
        self.strips.clear();
    }

    pub(crate) fn pixels(
        &mut self,
        font: &Font,
        (ch, set): (char, u16),
        drawn: &Glyph,
    ) -> Option<Arc<ImagePixels>> {
        let rect = drawn.rect?;
        if !self.pixels.contains_key(&(set, ch)) {
            self.load(font, set);
            let read = self.read(font, set, ch);
            self.pixels.insert((set, ch), read);
        }
        let (glyph, pixels) = self.pixels.get(&(set, ch))?.as_ref()?;
        let same = [glyph.left, glyph.top, glyph.right, glyph.bottom]
            == [drawn.left, drawn.top, drawn.right, drawn.bottom]
            && glyph.advance == drawn.advance
            && glyph.offset == drawn.offset
            && rect.texels(font.atlas) == (pixels.width, pixels.height);
        same.then(|| pixels.clone())
    }

    fn read(&mut self, font: &Font, set: u16, ch: char) -> Option<(Glyph, Arc<ImagePixels>)> {
        let providers = self.sets[set as usize].as_ref()?;
        let cell = providers.iter().find_map(|provider| match provider {
            Provider::Bitmap(filter, glyphs) if filter.passes(font.uniform, font.japanese) => {
                match glyphs.get(&ch) {
                    Some(BitmapGlyph::Sheet(cell)) => Some(cell),
                    _ => None,
                }
            }
            _ => None,
        })?;
        let glyph = cell.glyph;
        if glyph.right - glyph.left != cell.w as f32 || glyph.bottom - glyph.top != cell.h as f32 {
            return None;
        }
        let rgba = cell.pixels(&mut self.strips)?;
        let data = rgba.as_chunks::<4>().0.to_vec();
        Some((glyph, Arc::new(ImagePixels::new(cell.w, cell.h, data))))
    }
}



impl Font {
    pub(crate) fn reserve_quad_rows(&self) -> Option<[u32; 2]> {
        let region = &mut self.cache.borrow_mut().region;
        let limit = self.region.1.checked_sub(QUAD_ROWS)?;
        if region.cursor.1 + region.row + 1 > limit {
            return None;
        }
        region.reserved = QUAD_ROWS;
        Some([self.region.0 + limit, self.atlas.0])
    }

    pub(crate) fn release_quad_rows(&self) {
        let reserved = std::mem::take(&mut self.cache.borrow_mut().region.reserved);
        if reserved != 0 {
            self.glyphs_moved();
        }
    }

    pub(crate) fn glyphs_moved(&self) {
        self.generation.set(next_generation());
    }

    pub(crate) fn place_quad(
        &self,
        [x, y]: [u32; 2],
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) -> Rect {
        self.cache.borrow_mut().region.pending.push(Patch {
            x,
            y,
            width,
            height,
            rgba,
        });
        glyph_rect(x, y, width, height, self.atlas)
    }

    pub(crate) fn place_variant(&self, width: u32, height: u32, rgba: Vec<u8>) -> Option<Rect> {
        let region = &mut self.cache.borrow_mut().region;
        let full = region.full;
        let placed = region.place(width, height, rgba, self.atlas, self.region);
        region.full = full;
        let (x, y) = placed?;
        Some(glyph_rect(x, y, width, height, self.atlas))
    }
}
