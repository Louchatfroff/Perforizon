// SPDX-License-Identifier: GPL-3.0-only
// Copyright (c) Tektonikal
// Translated from https://github.com/Tektonikal/Tekst
// commit 2a1aa6cf9ec2d9b7fc23d94981b359e10ee255e8:
// src/main/java/tektonikal/tekst/GlyphBaker.java
use super::super::{HudBatch, NATIVE_HUD_TEXT, PreparedGlyph, Rect, rgba};
use super::Clock;
use super::text_cache::Source;
use super::text_data::{Pages, Renderable, Run, Stage};
use crate::fast_hash::FxHashMap;
use crate::font::{Font, Glyph, GlyphSources, ImagePixels};
use std::sync::Arc;

const SHADOW_VARIANT: usize = 0;
const BOLD_VARIANT: usize = 1;
const BOLD_SHADOW_VARIANT: usize = 2;
const VARIANT_COUNT: usize = 3;
const MAX_GLYPH_SIZE: i32 = 254;

const QUAD_TEXELS: u32 = 1 << 20;
const PAGE_SIZE: u32 = 256;
const PAGE_COUNT: usize = 16;



struct Image {
    width: i32,
    height: i32,
    data: Vec<[u8; 4]>,
}

impl Image {
    fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            data: vec![[0; 4]; (width * height) as usize],
        }
    }

    fn overlaps(&self, source: &ImagePixels, dx: i32, dy: i32) -> bool {
        (0..source.height).any(|y| {
            (0..source.width).any(|x| {
                let index = (y as i32 + dy) * self.width + x as i32 + dx;
                source.rgba(x, y)[3] != 0 && self.data[index as usize][3] != 0
            })
        })
    }

    fn blit(&mut self, source: &ImagePixels, dx: i32, dy: i32, tint: u32, quarter: bool) {
        for y in 0..source.height {
            for x in 0..source.width {
                let mut pixel = source.rgba(x, y);
                if pixel[3] == 0 {
                    continue;
                }
                if quarter {
                    pixel = [pixel[0] / 4, pixel[1] / 4, pixel[2] / 4, pixel[3]];
                }
                let index = (y as i32 + dy) * self.width + x as i32 + dx;
                self.data[index as usize] = multiply(pixel, tint);
            }
        }
    }

    fn paint(
        &mut self,
        source: &ImagePixels,
        [x, y]: [i32; 2],
        bold_offset: i32,
        tint: u32,
        quarter: bool,
    ) {
        self.blit(source, x, y, tint, quarter);
        if bold_offset != 0 {
            self.blit(source, x + bold_offset, y, tint, quarter);
        }
    }

    fn into_rgba(self) -> Vec<u8> {
        self.data.into_flattened()
    }
}

fn multiply(texel: [u8; 4], color: u32) -> [u8; 4] {
    let color = color.to_le_bytes();
    std::array::from_fn(|i| times(texel[i], color[i]))
}

fn times(channel: u8, other: u8) -> u8 {
    ((u32::from(channel) * u32::from(other) + 127) / 255) as u8
}

fn exact_shadow(pixels: &ImagePixels, color: u32) -> bool {
    if pixels.white {
        return exact_texel([255; 4], color);
    }
    pixels
        .data
        .iter()
        .all(|&texel| texel[3] == 0 || exact_texel(texel, color))
}

fn exact_texel(texel: [u8; 4], color: u32) -> bool {
    let color = color.to_le_bytes();
    (0..3).all(|i| times(texel[i] / 4, color[i]) == times(texel[i], color[i] / 4))
}

fn whole(value: f32) -> bool {
    value.fract() == 0.0
}

fn frac(value: f32) -> f32 {
    value - value.floor()
}

fn alpha(color: u32) -> u8 {
    (color >> 24) as u8
}



fn draws(glyph: &PreparedGlyph) -> bool {
    glyph.glyph.right > 0.0 || glyph.glyph.rect.is_some() || glyph.underline || glyph.strike
}

fn shadow_color(glyph: &PreparedGlyph, shadow: bool, world: bool) -> u32 {
    let color = match glyph.custom_shadow {
        Some(0) => return 0,
        Some(argb) => {
            let alpha = (argb >> 24) * (glyph.color >> 24) / 255;
            rgba(
                (argb >> 16) as u8,
                (argb >> 8) as u8,
                argb as u8,
                alpha as u8,
            )
        }
        None if !shadow => return 0,
        None => {
            let [r, g, b, a] = glyph.color.to_le_bytes();
            rgba(r / 4, g / 4, b / 4, a)
        }
    };
    if world || alpha(color) != 0 { color } else { 0 }
}

fn shadow_offset(glyph: &PreparedGlyph, shadow_color: u32) -> f32 {
    if shadow_color != 0 {
        glyph.glyph.offset
    } else {
        0.0
    }
}

fn bold_offset(glyph: &PreparedGlyph) -> f32 {
    if glyph.bold { glyph.glyph.offset } else { 0.0 }
}



pub(super) struct StringQuad {
    rect: Rect,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    baseline: Option<f32>,
    alpha: u8,
    depth: f32,
}

impl StringQuad {
    pub(super) fn render(&self, out: &mut HudBatch, world: bool) {
        let shear = |v: f32| self.baseline.map_or(0.0, |y| 1.0 - 0.25 * (v - y));
        let (above, below) = (shear(self.top), shear(self.bottom));
        let r = self.rect;
        let start = out.vertices.len();
        out.quad(
            [
                [self.left + above, self.top],
                [self.right + above, self.top],
                [self.right + below, self.bottom],
                [self.left + below, self.bottom],
            ],
            [[r.u0, r.v0], [r.u1, r.v0], [r.u1, r.v1], [r.u0, r.v1]],
            rgba(255, 255, 255, self.alpha),
        );
        for v in &mut out.vertices[start..] {
            v.depth = self.depth;
            v.text = if world { 0 } else { NATIVE_HUD_TEXT };
        }
    }
}



struct QuadPage {
    serial: u32,
    created: i64,
    used: i64,
    cursor: [u32; 2],
    row: u32,
}

impl QuadPage {
    fn add(&mut self, width: u32, height: u32) -> Option<[u32; 2]> {
        let [mut x, mut y] = self.cursor;
        let mut row = self.row;
        if x + width > PAGE_SIZE {
            x = 0;
            y += row + 1;
            row = 0;
        }
        if x + width > PAGE_SIZE || y + height > PAGE_SIZE {
            return None;
        }
        self.cursor = [x + width + 1, y];
        self.row = row.max(height);
        Some([x, y])
    }
}



#[derive(Clone, Copy, Default)]
enum Variant {
    #[default]
    Unknown,
    Refused,
    Baked(Glyph),
}

#[derive(Default)]
pub(super) struct GlyphBaker {
    glyphs: GlyphSources,
    sources: Vec<(char, u16)>,
    variants: FxHashMap<[u32; 2], [Variant; VARIANT_COUNT]>,
    quad_pages: [Option<QuadPage>; PAGE_COUNT],
    pub(super) evictions: u32,
    pub(super) resets: u32,
    area: Option<[u32; 2]>,
    crowded: bool,
    serial: u32,
    last_slot: usize,
    doomed: Option<usize>,
    last_doomed: Option<i64>,
    waiting: bool,
}

impl GlyphBaker {
    pub(super) fn load(&mut self, font: &Font) {
        let default = self.glyphs.font(None);
        self.glyphs.load(font, default);
    }

    pub(super) fn tick(&mut self) -> bool {
        let Some(slot) = self.doomed.take() else {
            return false;
        };
        self.quad_pages[slot] = None;
        self.evictions = self.evictions.wrapping_add(1);
        true
    }

    pub(super) fn clear_quad_pages(&mut self) {
        self.resets = self.resets.wrapping_add(1);
        self.doomed = None;
        self.quad_pages = Default::default();
        self.area = None;
    }

    pub(super) fn crowded(&mut self) {
        self.clear_quad_pages();
        self.crowded = true;
    }

    pub(super) fn reset_textures(&mut self) {
        self.clear_quad_pages();
        self.variants.clear();
        self.glyphs.forget();
        self.crowded = false;
    }

    pub(super) fn take_waiting(&mut self) -> bool {
        std::mem::take(&mut self.waiting)
    }

    pub(super) fn touch(&mut self, serial: u32, clock: &Clock) -> bool {
        let page = self
            .quad_pages
            .iter_mut()
            .flatten()
            .find(|page| page.serial == serial);
        page.map(|page| page.used = clock.frame_nanos).is_some()
    }

    pub(super) fn read_sources(&mut self, source: Source<'_>) {
        self.sources.clear();
        let text = source.text();
        let text = text.resolved();
        let text = crate::bidi::visual(&text);
        for (ch, style) in text.chars() {
            let font = self.glyphs.font(style.font.as_deref());
            self.sources.push((ch, font));
        }
    }

    fn pixels(&mut self, font: &Font, i: usize, glyph: &Glyph) -> Option<Arc<ImagePixels>> {
        let source = *self.sources.get(i)?;
        self.glyphs.pixels(font, source, glyph)
    }

    pub(super) fn glyphs_apart(&mut self, font: &Font, layout: &[PreparedGlyph]) -> bool {
        if self.sources.len() != layout.len() {
            return false;
        }
        let mut reach = f32::NEG_INFINITY;
        for (i, glyph) in layout.iter().enumerate() {
            if !draws(glyph) {
                continue;
            }
            let g = &glyph.glyph;
            let lines = glyph.underline || glyph.strike;
            let shear = if glyph.italic { 1.0 } else { 0.0 };
            let before = if lines && glyph.first { 1.0 } else { 0.0 };
            if glyph.x + g.left.min(0.0) - shear - before < reach {
                return false;
            }
            let right = self
                .pixels(font, i, g)
                .map_or(g.right, |pixels| g.left + pixels.used_width as f32);
            let end = right + bold_offset(glyph) + shear;
            reach = glyph.x + if lines { end.max(glyph.advance) } else { end };
        }
        true
    }

    pub(super) fn create(
        &mut self,
        font: &Font,
        i: usize,
        glyph: &PreparedGlyph,
        shadow: bool,
    ) -> Option<PreparedGlyph> {
        if !shadow
            || glyph.custom_shadow.is_some()
            || glyph.italic
            || glyph.strike
            || glyph.underline
            || alpha(glyph.color) != 255
        {
            return None;
        }
        let pixels = self.pixels(font, i, &glyph.glyph)?;
        if !exact_shadow(&pixels, glyph.color) {
            return None;
        }
        let shadowed = self.variant(font, &glyph.glyph, &pixels, SHADOW_VARIANT)?;
        Some(PreparedGlyph {
            glyph: shadowed,
            custom_shadow: Some(0),
            ..glyph.clone()
        })
    }

    pub(super) fn bold(
        &mut self,
        font: &Font,
        i: usize,
        glyph: &PreparedGlyph,
        y: f32,
        shadow: bool,
    ) -> Option<PreparedGlyph> {
        let shadow = shadow_color(glyph, shadow, false) != 0;
        let slot = if shadow {
            BOLD_SHADOW_VARIANT
        } else {
            BOLD_VARIANT
        };
        if glyph.italic
            || glyph.strike
            || glyph.underline
            || alpha(glyph.color) != 255
            || !whole(glyph.x + glyph.glyph.left)
            || !whole(y + glyph.glyph.top)
            || (shadow && glyph.custom_shadow.is_some())
        {
            return None;
        }
        let pixels = self.pixels(font, i, &glyph.glyph)?;
        if shadow && !exact_shadow(&pixels, glyph.color) {
            return None;
        }
        let bold = self.variant(font, &glyph.glyph, &pixels, slot)?;
        Some(PreparedGlyph {
            glyph: bold,
            custom_shadow: Some(0),
            bold: false,
            ..glyph.clone()
        })
    }

    fn variant(
        &mut self,
        font: &Font,
        glyph: &Glyph,
        pixels: &ImagePixels,
        slot: usize,
    ) -> Option<Glyph> {
        let rect = glyph.rect?;
        let variants = self
            .variants
            .entry([rect.u0.to_bits(), rect.v0.to_bits()])
            .or_default();
        if matches!(variants[slot], Variant::Unknown) {
            let made = bake(
                font,
                glyph,
                pixels,
                slot != SHADOW_VARIANT,
                slot != BOLD_VARIANT,
            );
            variants[slot] = made.map_or(Variant::Refused, Variant::Baked);
        }
        match variants[slot] {
            Variant::Baked(baked) => Some(baked),
            _ => None,
        }
    }

    pub(super) fn string_quads(
        &mut self,
        stage: &Stage<'_>,
        runs: &mut [Run],
        bold: bool,
        pages: &mut Pages,
        clock: &Clock,
    ) {
        if self.sources.len() != stage.layout.len() {
            return;
        }
        for run in runs {
            let mut stretch: Vec<usize> = Vec::with_capacity(run.range.len());
            let mut out: Vec<Renderable> = Vec::new();
            let mut whole_run = true;
            for i in run.range.clone() {
                let glyph = &stage.layout[i];
                if !draws(glyph) {
                    continue;
                }
                let fits = self.fits(stage, i, bold);
                let joins = fits
                    && stretch.first().is_none_or(|&first| {
                        let first = &stage.layout[first];
                        let lit = |glyph: &PreparedGlyph| {
                            shadow_color(glyph, stage.shadow, stage.world) == 0
                        };
                        same_grid(first, glyph) && (!stage.world || lit(first) == lit(glyph))
                    });
                if !joins {
                    if !stage.world {
                        whole_run = false;
                        break;
                    }
                    self.flush(stage, &mut stretch, &mut out, pages, clock);
                }
                if fits {
                    stretch.push(i);
                } else {
                    out.push(Renderable::Layout(i..i + 1));
                }
            }
            if whole_run {
                self.flush(stage, &mut stretch, &mut out, pages, clock);
                if out.iter().any(|out| matches!(out, Renderable::Quad(_))) {
                    *run = Run::new(out, run.range.clone());
                }
            }
        }
    }

    fn fits(&mut self, stage: &Stage<'_>, i: usize, bold: bool) -> bool {
        let glyph = &stage.layout[i];
        let shadow_color = shadow_color(glyph, stage.shadow, stage.world);
        let (shadow, thick) = (shadow_offset(glyph, shadow_color), bold_offset(glyph));
        (!glyph.italic || shadow == 0.0)
            && (!glyph.bold || (stage.world || bold) && thick >= 1.0)
            && !glyph.underline
            && !glyph.strike
            && (alpha(glyph.color) == 255 || (shadow == 0.0 && thick == 0.0))
            && (shadow_color == 0 || alpha(shadow_color) == 255)
            && whole(shadow)
            && whole(thick)
            && self
                .pixels(&stage.atlas.font, i, &glyph.glyph)
                .is_some_and(|pixels| pixels.binary_alpha)
    }

    fn flush(
        &mut self,
        stage: &Stage<'_>,
        stretch: &mut Vec<usize>,
        out: &mut Vec<Renderable>,
        pages: &mut Pages,
        clock: &Clock,
    ) {
        let quad = (stretch.len() >= 2)
            .then(|| self.string_quad(stage, stretch, pages, clock))
            .flatten();
        match quad {
            Some(quad) => out.push(Renderable::Quad(quad)),
            None => out.extend(stretch.iter().map(|&i| Renderable::Layout(i..i + 1))),
        }
        stretch.clear();
    }

    fn string_quad(
        &mut self,
        stage: &Stage<'_>,
        glyphs: &[usize],
        pages: &mut Pages,
        clock: &Clock,
    ) -> Option<StringQuad> {
        let font = &stage.atlas.font;
        let first = &stage.layout[*glyphs.first()?];
        let fx = frac(first.x + first.glyph.left);
        let fy = frac(stage.y + first.glyph.top);
        let place = |glyph: &PreparedGlyph| {
            [
                (glyph.x + glyph.glyph.left - fx) as i32,
                (stage.y + glyph.glyph.top - fy) as i32,
            ]
        };
        let (mut min, mut max) = ([i32::MAX; 2], [i32::MIN; 2]);
        for &i in glyphs {
            let glyph = &stage.layout[i];
            let pixels = self.pixels(font, i, &glyph.glyph)?;
            let [x, y] = place(glyph);
            let color = shadow_color(glyph, stage.shadow, stage.world);
            let shadow = shadow_offset(glyph, color) as i32;
            let bold = bold_offset(glyph) as i32;
            min = [min[0].min(x), min[1].min(y)];
            max = [
                max[0].max(x + pixels.width as i32 + shadow + bold),
                max[1].max(y + pixels.height as i32 + shadow),
            ];
        }
        let (width, height) = (max[0] - min[0], max[1] - min[1]);
        if width > MAX_GLYPH_SIZE || height > MAX_GLYPH_SIZE {
            return None;
        }
        let opacity = alpha(first.color);
        let mut image = Image::new(width, height);
        for shadows in [true, false] {
            for &i in glyphs {
                let glyph = &stage.layout[i];
                let shade = shadow_color(glyph, stage.shadow, stage.world);
                if shadows && shade == 0 {
                    continue;
                }
                let pixels = self.pixels(font, i, &glyph.glyph)?;
                let [x, y] = place(glyph);
                let (x, y) = (x - min[0], y - min[1]);
                if opacity != 255 && image.overlaps(&pixels, x, y) {
                    return None;
                }
                let bold = bold_offset(glyph) as i32;
                if shadows {
                    let shadow = shadow_offset(glyph, shade) as i32;
                    image.paint(&pixels, [x + shadow, y + shadow], bold, shade, false);
                } else {
                    let color = glyph.color | 0xFF00_0000;
                    image.paint(&pixels, [x, y], bold, color, false);
                }
            }
        }
        let rect = self.stitch_quad(font, image, pages, clock)?;
        let lifted = stage.world && shadow_color(first, stage.shadow, true) != 0;
        let (left, top) = (min[0] as f32 + fx, min[1] as f32 + fy);
        Some(StringQuad {
            rect,
            left,
            top,
            right: left + width as f32,
            bottom: top + height as f32,
            baseline: first.italic.then_some(stage.y),
            alpha: opacity,
            depth: if lifted { 0.03 } else { 0.0 },
        })
    }

    fn stitch_quad(
        &mut self,
        font: &Font,
        image: Image,
        pages: &mut Pages,
        clock: &Clock,
    ) -> Option<Rect> {
        if self.crowded {
            return None;
        }
        if self.area.is_none() {
            self.area = font.reserve_quad_rows();
            self.crowded = self.area.is_none();
        }
        let [area_y, area_width] = self.area?;
        let page_limit = ((QUAD_TEXELS / (PAGE_SIZE * PAGE_SIZE)).min(area_width / PAGE_SIZE)
            as usize)
            .clamp(1, PAGE_COUNT);
        let (width, height) = (image.width as u32, image.height as u32);
        let mut placed = None;
        let mut free = None;
        let mut oldest: Option<(usize, i64)> = None;
        for i in 0..page_limit {
            let slot = (self.last_slot + i) % page_limit;
            let Some(page) = &mut self.quad_pages[slot] else {
                free = Some(slot);
                break;
            };
            if let Some(at) = page.add(width, height) {
                placed = Some((slot, at));
                break;
            }
            if oldest.is_none_or(|(_, used)| page.used < used) {
                oldest = Some((slot, page.used));
            }
        }
        let now = clock.frame_nanos;
        let (slot, [x, y]) = match (placed, free) {
            (Some(placed), _) => placed,
            (None, Some(slot)) => {
                self.serial = self.serial.wrapping_add(1);
                let mut page = QuadPage {
                    serial: self.serial,
                    created: now,
                    used: now,
                    cursor: [0, 0],
                    row: 0,
                };
                let at = page.add(width, height)?;
                self.quad_pages[slot] = Some(page);
                (slot, at)
            }
            (None, None) => {
                self.doom(oldest?, now);
                return None;
            }
        };
        self.last_slot = slot;
        let page = self.quad_pages[slot].as_mut()?;
        page.used = now;
        if !pages.contains(&page.serial) {
            pages.push(page.serial);
        }
        let origin = [slot as u32 * PAGE_SIZE + x, area_y + y];
        Some(font.place_quad(origin, width, height, image.into_rgba()))
    }

    fn doom(&mut self, (oldest, used): (usize, i64), now: i64) {
        if now - used >= 1_000_000_000 {
            self.doomed = Some(oldest);
            self.waiting = true;
        } else if self.doomed.is_none()
            && self
                .last_doomed
                .is_none_or(|last| now - last > 10_000_000_000)
        {
            self.doomed = self
                .quad_pages
                .iter()
                .enumerate()
                .filter_map(|(slot, page)| Some((slot, page.as_ref()?.created)))
                .min_by_key(|&(_, created)| created)
                .map(|(slot, _)| slot);
            self.last_doomed = Some(now);
        }
    }
}



fn bake(
    font: &Font,
    glyph: &Glyph,
    pixels: &ImagePixels,
    bold: bool,
    shadow: bool,
) -> Option<Glyph> {
    let offset = glyph.offset as i32;
    if !pixels.binary_alpha || offset as f32 != glyph.offset || offset <= 0 {
        return None;
    }
    let so = if shadow { offset } else { 0 };
    let bo = if bold { offset } else { 0 };
    let (width, height) = (
        pixels.width as i32 + so + bo,
        pixels.height as i32 + so,
    );
    if width > MAX_GLYPH_SIZE || height > MAX_GLYPH_SIZE {
        return None;
    }
    let mut image = Image::new(width, height);
    if shadow {
        image.paint(pixels, [so, so], bo, u32::MAX, true);
    }
    image.paint(pixels, [0, 0], bo, u32::MAX, false);
    let rect = font.place_variant(width as u32, height as u32, image.into_rgba())?;
    Some(Glyph {
        rect: Some(rect),
        right: glyph.left + width as f32,
        bottom: glyph.top + height as f32,
        ..*glyph
    })
}

fn same_grid(first: &PreparedGlyph, glyph: &PreparedGlyph) -> bool {
    let offset = [
        glyph.x + glyph.glyph.left - frac(first.x + first.glyph.left),
        glyph.glyph.top - first.glyph.top,
    ];
    alpha(glyph.color) == alpha(first.color)
        && whole(offset[0])
        && whole(offset[1])
        && glyph.italic == first.italic
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shadow_is_exact_only_where_both_roundings_agree() {
        assert!(exact_texel([255; 4], rgba(255, 255, 255, 255)));
        for c in 0..=255u8 {
            let color = rgba(c, c, c, 255);
            let texel = [200, 200, 200, 255];
            let same = times(200 / 4, c) == times(200, c / 4);
            assert_eq!(exact_texel(texel, color), same);
        }
    }

    #[test]
    fn a_later_front_covers_an_earlier_shadow() {
        let dot = ImagePixels::new(1, 1, vec![[255; 4]]);
        let mut image = Image::new(3, 2);
        image.paint(&dot, [1, 1], 0, rgba(63, 63, 63, 255), false);
        image.paint(&dot, [0, 0], 1, rgba(255, 0, 0, 255), false);
        assert_eq!(image.data[0], [255, 0, 0, 255]);
        assert_eq!(image.data[1], [255, 0, 0, 255]);
        assert_eq!(image.data[4], [63, 63, 63, 255]);
        assert!(image.overlaps(&dot, 1, 1));
        assert!(!image.overlaps(&dot, 2, 0));
    }

    #[test]
    fn a_page_gives_places_that_do_not_touch() {
        let mut page = QuadPage {
            serial: 1,
            created: 0,
            used: 0,
            cursor: [0, 0],
            row: 0,
        };
        assert_eq!(page.add(200, 9), Some([0, 0]));
        assert_eq!(page.add(55, 12), Some([201, 0]));
        assert_eq!(page.add(200, 9), Some([0, 13]));
        assert_eq!(page.add(10, 250), None);
        assert_eq!(page.add(20, 9), Some([201, 13]));
    }
}
