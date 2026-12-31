// SPDX-License-Identifier: GPL-3.0-only
// Copyright (c) Tektonikal
// Translated from https://github.com/Tektonikal/Tekst
// commit 2a1aa6cf9ec2d9b7fc23d94981b359e10ee255e8:
// src/main/java/tektonikal/tekst/TextData.java
use super::super::{HudAtlas, HudBatch, HudVertex, PreparedGlyph};
use super::glyph_baker::{GlyphBaker, StringQuad};
use super::text_cache::Source;
use super::{BakedText, Clock, Plain, RECOLOURED};
use smallvec::SmallVec;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

pub(super) type Pages = SmallVec<[u32; 2]>;

pub(super) struct TextData {
    layout: Vec<PreparedGlyph>,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    color: u32,
    shadow: bool,
    runs: Vec<Run>,
    bold_runs: Vec<Run>,
    bold: bool,
    since: i64,
    seen: i64,
    quad_pages: Option<Pages>,
    evictions: u32,
    resets: u32,
    touched: i64,
    submitted: u32,
    placed: bool,
    altered: u8,
    plain: Option<Arc<Plain>>,
}

impl TextData {
    pub(super) fn new(
        scratch: &mut Vec<PreparedGlyph>,
        [x, y]: [f32; 2],
        color: u32,
        shadow: bool,
        clock: &Clock,
    ) -> Self {
        Self {
            layout: std::mem::take(scratch),
            x,
            y,
            dx: 0.0,
            dy: 0.0,
            color,
            shadow,
            runs: Vec::new(),
            bold_runs: Vec::new(),
            bold: false,
            since: clock.frame_nanos,
            seen: clock.frame_nanos,
            quad_pages: None,
            evictions: 0,
            resets: 0,
            touched: 0,
            submitted: 0,
            placed: false,
            altered: 0,
            plain: None,
        }
    }

    pub(super) fn place(
        &mut self,
        scratch: &mut Vec<PreparedGlyph>,
        [x, y]: [f32; 2],
        color: u32,
        shadow: bool,
        same: bool,
        clock: &Clock,
    ) -> bool {
        if self.color == color
            && self.shadow == shadow
            && (same || self.placed)
            && self.follow(scratch, x, y)
        {
            return true;
        }
        std::mem::swap(&mut self.layout, scratch);
        self.x = x;
        self.y = y;
        self.dx = 0.0;
        self.dy = 0.0;
        self.color = color;
        self.shadow = shadow;
        self.drop_baked();
        self.bold = false;
        self.since = clock.frame_nanos;
        self.seen = clock.frame_nanos;
        self.submitted = 0;
        self.placed = false;
        self.altered = 0;
        false
    }

    fn follow(&mut self, moved: &[PreparedGlyph], x: f32, y: f32) -> bool {
        let (dx, dy) = (x - self.x, y - self.y);
        if self.y + dy != y || !same_layout(&self.layout, moved, dx) {
            return false;
        }
        self.dx = dx;
        self.dy = dy;
        true
    }

    fn register(&mut self, clock: &Clock) {
        if self.submitted != 0 && self.submitted != clock.frames {
            self.placed = true;
        }
        self.submitted = clock.frames;
    }

    pub(super) fn submit(
        &mut self,
        out: &mut HudBatch,
        atlas: &HudAtlas,
        source: Source<'_>,
        world: bool,
        string_quads: bool,
        clock: &mut Clock,
        baker: &mut GlyphBaker,
    ) {
        self.check_quad_pages(clock, baker);
        self.register(clock);
        if !self.placed {
            out.emit_prepared_glyphs(atlas, &self.layout, self.y, self.shadow, world, None);
            return;
        }
        if let Some(plain) = &self.plain {
            let altered = plain.altered.load(Ordering::Relaxed);
            if altered & !self.altered != 0 {
                self.altered |= altered;
                self.drop_baked();
            }
        }
        if self.runs.is_empty() {
            self.runs = self.collect_runs(atlas, source, world, false, baker);
        }
        let pose = [self.dx, self.dy];
        let bakes = self.altered & RECOLOURED == 0;
        if string_quads
            && self.quad_pages.is_none()
            && bakes
            && (!world || pose == [0.0; 2])
            && self.steady(clock)
            && clock.quad_time_left()
        {
            let start = Instant::now();
            let mut pages = Pages::new();
            let stage = Stage::new(atlas, &self.layout, self.y, self.shadow, world);
            baker.read_sources(source);
            baker.string_quads(&stage, &mut self.runs, false, &mut pages, clock);
            baker.string_quads(&stage, &mut self.bold_runs, true, &mut pages, clock);
            clock.spent(start);
            self.quad_pages = (!baker.take_waiting() || !pages.is_empty()).then_some(pages);
        }
        let mut use_bold = false;
        if self.bold
            && !world
            && self.altered == 0
            && bold_is_exact(out, pose)
            && (!self.bold_runs.is_empty() || self.quad_pages.is_none() || clock.quad_time_left())
        {
            if self.bold_runs.is_empty() {
                let start = Instant::now();
                self.bold_runs = self.collect_runs(atlas, source, world, true, baker);
                if let Some(mut pages) = self.quad_pages.take() {
                    let stage = Stage::new(atlas, &self.layout, self.y, self.shadow, world);
                    baker.string_quads(&stage, &mut self.bold_runs, true, &mut pages, clock);
                    self.quad_pages = Some(pages);
                }
                clock.spent(start);
            }
            use_bold = true;
        }
        let stage = Stage::new(atlas, &self.layout, self.y, self.shadow, world);
        let runs = if use_bold {
            &mut self.bold_runs
        } else {
            &mut self.runs
        };
        let baked = !world && runs.iter().any(Run::is_baked);
        if baked && self.plain.is_none() {
            let start = out.vertices.len();
            stage.plain(out, 0..stage.layout.len());
            self.plain = Some(Arc::new(Plain::new(out.vertices[start..].to_vec())));
            out.vertices.truncate(start);
        }
        let start = out.vertices.len();
        for run in runs {
            run.build(&stage, pose, out);
        }
        if let Some(plain) = self.plain.as_ref().filter(|_| baked) {
            out.baked_text.push(BakedText {
                range: start..out.vertices.len(),
                pose,
                bold: use_bold,
                loose: false,
                plain: plain.clone(),
            });
        }
    }

    fn check_quad_pages(&mut self, clock: &Clock, baker: &mut GlyphBaker) {
        if self.resets != baker.resets {
            self.resets = baker.resets;
            self.drop_baked();
            return;
        }
        let Some(pages) = &self.quad_pages else {
            return;
        };
        if self.evictions == baker.evictions && clock.frame_nanos - self.touched < 250_000_000 {
            return;
        }
        self.evictions = baker.evictions;
        self.touched = clock.frame_nanos;
        if !pages.iter().all(|&page| baker.touch(page, clock)) {
            self.drop_baked();
        }
    }

    fn drop_baked(&mut self) {
        self.quad_pages = None;
        self.runs.clear();
        self.bold_runs.clear();
        self.plain = None;
    }

    fn steady(&mut self, clock: &Clock) -> bool {
        if clock.frame_nanos - self.seen > 250_000_000 {
            self.since = clock.frame_nanos;
        }
        self.seen = clock.frame_nanos;
        self.seen - self.since > 2_000_000_000
    }

    fn collect_runs(
        &mut self,
        atlas: &HudAtlas,
        source: Source<'_>,
        world: bool,
        bake_bold: bool,
        baker: &mut GlyphBaker,
    ) -> Vec<Run> {
        let font = &atlas.font;
        let bakes = !world && self.altered & RECOLOURED == 0;
        let apart = bakes && {
            baker.read_sources(source);
            baker.glyphs_apart(font, &self.layout)
        };
        let mut runs = RunBuilder::new(apart);
        for (i, glyph) in self.layout.iter().enumerate() {
            let baked = if !apart {
                None
            } else if glyph.bold {
                self.bold = true;
                bake_bold
                    .then(|| baker.bold(font, i, glyph, self.y, self.shadow))
                    .flatten()
            } else {
                baker.create(font, i, glyph, self.shadow)
            };
            runs.add(i, glyph, baked);
        }
        runs.build()
    }
}



fn same_layout(origin: &[PreparedGlyph], moved: &[PreparedGlyph], dx: f32) -> bool {
    let bounds = |glyph: &PreparedGlyph| {
        let g = &glyph.glyph;
        let uv = g.rect.map(|r| [r.u0, r.v0, r.u1, r.v1]);
        (uv, [g.left, g.top, g.right, g.bottom, g.offset])
    };
    let look = |glyph: &PreparedGlyph| {
        (
            glyph.color,
            glyph.custom_shadow,
            glyph.advance,
            [
                glyph.bold,
                glyph.italic,
                glyph.underline,
                glyph.strike,
                glyph.first,
            ],
        )
    };
    origin.len() == moved.len()
        && origin
            .iter()
            .zip(moved)
            .all(|(a, b)| a.x + dx == b.x && bounds(a) == bounds(b) && look(a) == look(b))
}

fn bold_is_exact(batch: &HudBatch, pose: [f32; 2]) -> bool {
    let gui = batch.scale;
    let (scale, at) = match batch.placement {
        Some(to) => (to.scale * gui, [to.at(0, pose[0]), to.at(1, pose[1])]),
        None => (gui, pose),
    };
    let whole = |value: f32| value.fract() == 0.0;
    (1.0..=4.0).contains(&scale) && whole(scale) && whole(at[0] * gui) && whole(at[1] * gui)
}



pub(super) struct Stage<'a> {
    pub atlas: &'a HudAtlas,
    pub layout: &'a [PreparedGlyph],
    pub y: f32,
    pub shadow: bool,
    pub world: bool,
}

impl<'a> Stage<'a> {
    fn new(
        atlas: &'a HudAtlas,
        layout: &'a [PreparedGlyph],
        y: f32,
        shadow: bool,
        world: bool,
    ) -> Self {
        Self {
            atlas,
            layout,
            y,
            shadow,
            world,
        }
    }

    fn plain(&self, out: &mut HudBatch, range: Range<usize>) {
        self.glyphs(out, &self.layout[range]);
    }

    fn glyphs(&self, out: &mut HudBatch, glyphs: &[PreparedGlyph]) {
        out.emit_prepared_glyphs(self.atlas, glyphs, self.y, self.shadow, self.world, None);
    }
}



fn translate(vertices: &mut [HudVertex], pose: [f32; 2]) {
    if pose != [0.0; 2] {
        for v in vertices {
            v.pos[0] += pose[0];
            v.pos[1] += pose[1];
        }
    }
}



pub(super) enum Renderable {
    Layout(Range<usize>),
    Glyphs(Vec<PreparedGlyph>),
    Quad(StringQuad),
}

struct RunBuilder {
    runs: Vec<Run>,
    start: usize,
    end: usize,
    view: Option<u32>,
    glyphs: Vec<PreparedGlyph>,
    baked: bool,
    apart: bool,
}

impl RunBuilder {
    fn new(apart: bool) -> Self {
        Self {
            runs: Vec::with_capacity(1),
            start: 0,
            end: 0,
            view: None,
            glyphs: Vec::new(),
            baked: false,
            apart,
        }
    }

    fn add(&mut self, i: usize, glyph: &PreparedGlyph, baked: Option<PreparedGlyph>) {
        if self.apart && glyph.glyph.right > 0.0 {
            let view = glyph.glyph.offset.to_bits();
            if self.view.is_some_and(|last| last != view) {
                self.end_run();
            }
            self.view = Some(view);
        }
        self.end = i + 1;
        if self.apart {
            self.baked |= baked.is_some();
            self.glyphs.push(baked.unwrap_or_else(|| glyph.clone()));
        }
    }

    fn end_run(&mut self) {
        if self.start == self.end {
            return;
        }
        let range = self.start..self.end;
        self.start = self.end;
        let renderable = if std::mem::take(&mut self.baked) {
            Renderable::Glyphs(std::mem::take(&mut self.glyphs))
        } else {
            self.glyphs.clear();
            Renderable::Layout(range.clone())
        };
        self.runs.push(Run::new(vec![renderable], range));
    }

    fn build(mut self) -> Vec<Run> {
        self.end_run();
        self.runs
    }
}



pub(super) struct Run {
    pub renderables: Vec<Renderable>,
    pub range: Range<usize>,
    mesh: Option<Vec<HudVertex>>,
    mesh_pose: [f32; 2],
    last_pose: [f32; 2],
    uses: u32,
    strikes: u32,
    dynamic: bool,
}

impl Run {
    pub(super) fn new(renderables: Vec<Renderable>, range: Range<usize>) -> Self {
        Self {
            renderables,
            range,
            mesh: None,
            mesh_pose: [0.0; 2],
            last_pose: [f32::NAN; 2],
            uses: 0,
            strikes: 0,
            dynamic: false,
        }
    }

    fn is_baked(&self) -> bool {
        !matches!(self.renderables[..], [Renderable::Layout(_)])
    }

    fn build(&mut self, stage: &Stage<'_>, pose: [f32; 2], out: &mut HudBatch) {
        if self.dynamic || !self.mesh_ready(stage, pose, out) {
            self.render(stage, pose, out);
            return;
        }
        if let Some(mesh) = &self.mesh {
            out.vertices.extend_from_slice(mesh);
        }
    }

    fn mesh_ready(&mut self, stage: &Stage<'_>, pose: [f32; 2], out: &mut HudBatch) -> bool {
        if self.mesh.is_some() && self.mesh_pose == pose {
            if !self.should_probe() || self.probe_matches(stage, pose, out) {
                return true;
            }
            self.strikes += 1;
            if self.strikes >= 2 {
                return self.give_up();
            }
        } else {
            let stable = self.last_pose == pose;
            self.last_pose = pose;
            if !stable {
                return false;
            }
        }
        self.capture_mesh(stage, pose, out);
        true
    }

    fn should_probe(&mut self) -> bool {
        self.uses = self.uses.wrapping_add(1);
        self.uses & self.uses.wrapping_sub(1) == 0 || self.uses & 63 == 0
    }

    fn probe_matches(&mut self, stage: &Stage<'_>, pose: [f32; 2], out: &mut HudBatch) -> bool {
        let start = out.vertices.len();
        match self.renderables.first() {
            Some(Renderable::Layout(range)) => {
                stage.plain(out, range.start..(range.start + 1).min(range.end));
            }
            Some(Renderable::Glyphs(glyphs)) => stage.glyphs(out, &glyphs[..glyphs.len().min(1)]),
            Some(Renderable::Quad(quad)) => quad.render(out, stage.world),
            None => {}
        }
        translate(&mut out.vertices[start..], pose);
        let probe = &out.vertices[start..];
        let probe = &probe[..probe.len().min(6)];
        let mesh = self.mesh.as_deref().unwrap_or_default();
        let matches = mesh.get(..probe.len()).is_some_and(|head| {
            bytemuck::cast_slice::<HudVertex, u8>(head)
                == bytemuck::cast_slice::<HudVertex, u8>(probe)
        });
        out.vertices.truncate(start);
        if matches {
            self.strikes = 0;
        }
        matches
    }

    fn capture_mesh(&mut self, stage: &Stage<'_>, pose: [f32; 2], out: &mut HudBatch) {
        let start = out.vertices.len();
        self.render(stage, pose, out);
        let mesh = self.mesh.get_or_insert_default();
        mesh.clear();
        mesh.extend_from_slice(&out.vertices[start..]);
        out.vertices.truncate(start);
        self.mesh_pose = pose;
        self.uses = 0;
    }

    fn give_up(&mut self) -> bool {
        self.dynamic = true;
        self.mesh = None;
        false
    }

    fn render(&self, stage: &Stage<'_>, pose: [f32; 2], out: &mut HudBatch) {
        let start = out.vertices.len();
        for renderable in &self.renderables {
            match renderable {
                Renderable::Layout(range) => stage.plain(out, range.clone()),
                Renderable::Glyphs(glyphs) => stage.glyphs(out, glyphs),
                Renderable::Quad(quad) => quad.render(out, stage.world),
            }
        }
        translate(&mut out.vertices[start..], pose);
    }
}
