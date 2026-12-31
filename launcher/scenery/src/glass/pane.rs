use super::{texels, Pieces, PIECES};
use crate::scene::Backdrop;
use gpui::{
    canvas, div, point, prelude::*, px, rgb, size, AnyElement, Bounds, BoxShadow, Corners, Div,
    Hsla, Pixels, RenderImage, Window,
};
use horizon_theme::glass::{Glass, ON_LIGHT};
use horizon_theme::style::Pane;
use std::sync::Arc;

const DIM: f32 = 0.62;
const BENDS: usize = 3;
const GRAIN: u32 = 256;



#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    Veiled,
    Bare,
}

#[derive(Default)]
pub(super) struct Panes {
    pane: Option<&'static Pane>,
    images: [Option<Arc<RenderImage>>; 2],
    made_for: (u32, (f32, f32)),
    grain: Option<Arc<RenderImage>>,
}

pub fn set_pane(pane: Option<&'static Pane>) {
    PIECES.with_borrow_mut(|p| {
        if p.panes.pane != pane {
            retire(p);
            p.panes.pane = pane;
            p.generation += 1;
        }
    });
}

pub fn styled() -> bool {
    pane().is_some()
}

pub(super) fn pane() -> Option<&'static Pane> {
    PIECES.with_borrow(|p| p.panes.pane)
}

pub fn worst_behind(dark: bool) -> u32 {
    let most = (DIM * 255.).round() as u32;
    let channel = if dark { most } else { 255 - most };
    channel << 16 | channel << 8 | channel
}



fn retire(p: &mut Pieces) {
    p.retired
        .extend(p.panes.images.iter_mut().filter_map(Option::take));
}

fn image(p: &mut Pieces, layer: Layer, window: (f32, f32)) -> Option<Arc<RenderImage>> {
    let wanted = (p.generation, window);
    if p.panes.made_for != wanted {
        retire(p);
        p.panes.made_for = wanted;
    }
    let slot = layer as usize;
    if p.panes.images[slot].is_none() {
        let made = build(p.source()?, &p.look, p.light, layer, window);
        p.panes.images[slot] = Some(made);
    }
    p.panes.images[slot].clone()
}

fn build(
    backdrop: &Backdrop,
    look: &Glass,
    light: bool,
    layer: Layer,
    (vw, vh): (f32, f32),
) -> Arc<RenderImage> {
    let (cols, rows) = texels(vw, vh);
    let veil = [16, 8, 0].map(|s| ((look.plate >> s) & 255) as f32 / 255.);
    let part = match layer {
        Layer::Veiled => look.plate_alpha,
        Layer::Bare => 0.,
    };
    let lift = if light { 1. - DIM } else { 0. };
    let mut buf = image::RgbaImage::new(cols + 2, rows + 2);
    for (row, line) in buf.rows_mut().enumerate() {
        let y = (row as f32 - 0.5) * vh / rows as f32;
        for (col, texel) in line.enumerate() {
            let x = (col as f32 - 0.5) * vw / cols as f32;
            let behind = backdrop
                .at(false, x as f64, y as f64)
                .map(|c| c * DIM + lift);
            let [r, g, b] = [0, 1, 2].map(|i| {
                ((veil[i] * part + behind[i] * (1. - part)) * 255.).round() as u8
            });
            *texel = image::Rgba([b, g, r, 255]);
        }
    }
    Arc::new(RenderImage::new([image::Frame::new(buf)]))
}

fn grain(strength: f32) -> Arc<RenderImage> {
    let mut state = 0x9e37_79b9u32;
    let most = strength * 2. * 255.;
    let buf = image::RgbaImage::from_fn(GRAIN, GRAIN, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let tone = if state & 1 == 0 { 0 } else { 255 };
        let alpha = ((state >> 24) as f32 / 255. * most).round() as u8;
        image::Rgba([tone, tone, tone, alpha])
    });
    Arc::new(RenderImage::new([image::Frame::new(buf)]))
}



fn within(b: Bounds<Pixels>, inset: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(b.origin.x + px(inset), b.origin.y + px(inset)),
        size(
            b.size.width - px(inset * 2.),
            b.size.height - px(inset * 2.),
        ),
    )
}

fn empty(b: &Bounds<Pixels>) -> bool {
    f32::from(b.size.width) <= 0. || f32::from(b.size.height) <= 0.
}

fn bent(image: (f32, f32), around: (f32, f32), bend: f32) -> (f32, f32) {
    let half = around.1 / 2.;
    let centre = around.0 + half;
    let scale = half / (half - bend.min(half * 0.3));
    (centre + (image.0 - centre) * scale, image.1 * scale)
}

fn bent_bounds(image: Bounds<Pixels>, around: Bounds<Pixels>, bend: f32) -> Bounds<Pixels> {
    if bend <= 0. {
        return image;
    }
    let (x, w) = bent(
        (image.origin.x.into(), image.size.width.into()),
        (around.origin.x.into(), around.size.width.into()),
        bend,
    );
    let (y, h) = bent(
        (image.origin.y.into(), image.size.height.into()),
        (around.origin.y.into(), around.size.height.into()),
        bend,
    );
    Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
}



fn rim(pane: &Pane, light: bool) -> (Hsla, Hsla) {
    if pane.specular > 0. {
        return (
            gpui::white().opacity((pane.rim + pane.specular).min(1.)),
            gpui::white().opacity(pane.rim * 0.5),
        );
    }
    let soft = if light {
        Hsla::from(rgb(ON_LIGHT))
    } else {
        gpui::white()
    }
    .opacity(pane.rim);
    (soft, soft)
}

fn paint(bounds: Bounds<Pixels>, radius: f32, layer: Layer, window: &mut Window) {
    let viewport = window.viewport_size();
    let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
    if vw <= 0. || vh <= 0. || empty(&bounds) {
        return;
    }
    let made = PIECES.with_borrow_mut(|p| {
        let pane = p.panes.pane?;
        let image = image(p, layer, (vw, vh))?;
        let grain = (pane.grain > 0.).then(|| {
            p.panes
                .grain
                .get_or_insert_with(|| grain(pane.grain))
                .clone()
        });
        Some((pane, image, grain, p.light))
    });
    let Some((pane, image, grain, light)) = made else {
        let plate: Hsla = PIECES.with_borrow(|p| rgb(p.look.plate).into());
        window.paint_quad(gpui::fill(bounds, plate).corner_radii(Corners::all(px(radius))));
        return;
    };



    let (cols, rows) = texels(vw, vh);
    let (tx, ty) = (vw / cols as f32, vh / rows as f32);
    let whole = Bounds::new(
        point(-px(tx), -px(ty)),
        viewport + size(px(tx * 2.), px(ty * 2.)),
    );
    let edged = radius > 0. && layer == Layer::Veiled;
    let edge = if edged { pane.rim_width } else { 0. };
    if edged {
        let (top, foot) = rim(pane, light);
        let rim = gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(top, 0.),
            gpui::linear_color_stop(foot, 1.),
        );
        window.paint_quad(gpui::fill(bounds, rim).corner_radii(Corners::all(px(radius))));
    }



    let bends = if edged && pane.refraction > 0. {
        BENDS
    } else {
        0
    };
    for step in 0..=bends {
        let part = step as f32 / bends.max(1) as f32;
        let inset = edge + pane.refraction_edge * part;
        let seen = within(bounds, inset);
        if empty(&seen) {
            break;
        }
        let bend = if bends == 0 {
            0.
        } else {
            pane.refraction * (1. - part) * (1. - part)
        };
        let corner = (radius - inset).max(radius * 0.3);
        let _ = window.paint_image(
            seen,
            bent_bounds(whole, bounds, bend),
            Corners::all(px(corner)),
            image.clone(),
            0,
            false,
        );
    }



    let Some(grain) = grain else {
        return;
    };
    let seen = within(bounds, edge);
    let (w, h) = (f32::from(seen.size.width), f32::from(seen.size.height));
    let side = GRAIN as f32;
    let round = |on: bool| px(if on { (radius - edge).max(0.) } else { 0. });
    for row in 0..(h / side).ceil().max(0.) as u32 {
        for col in 0..(w / side).ceil().max(0.) as u32 {
            let (x, y) = (col as f32 * side, row as f32 * side);
            let (left, right) = (col == 0, x + side >= w);
            let (top, foot) = (row == 0, y + side >= h);
            let tile = Bounds::new(
                point(seen.origin.x + px(x), seen.origin.y + px(y)),
                size(px(side), px(side)),
            );
            let corners = Corners {
                top_left: round(top && left),
                top_right: round(top && right),
                bottom_right: round(foot && right),
                bottom_left: round(foot && left),
            };
            let _ = window.paint_image(seen, tile, corners, grain.clone(), 0, false);
        }
    }
}



fn cover(radius: f32, layer: Layer) -> AnyElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| paint(bounds, radius, layer, window),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

pub(super) fn glass(radius: f32) -> AnyElement {
    cover(radius, Layer::Veiled)
}

pub fn sheet() -> Option<AnyElement> {
    let pane = pane()?;
    if pane.specular <= 0. {
        return Some(cover(0., Layer::Bare));
    }
    let light = PIECES.with_borrow(|p| p.light);
    let shade = if light { gpui::white() } else { gpui::black() };
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(shade.opacity(1. - DIM))
            .into_any_element(),
    )
}

pub fn frame_back() -> Option<AnyElement> {
    styled().then(|| glass(0.))
}

pub(super) fn veil() -> Option<Hsla> {
    PIECES.with_borrow(|p| {
        p.panes
            .pane
            .map(|_| Hsla::from(rgb(p.look.plate)).opacity(p.look.plate_alpha))
    })
}

pub(super) fn shadow() -> Vec<BoxShadow> {
    pane().map_or_else(Vec::new, |pane| {
        vec![BoxShadow {
            color: gpui::black().opacity(pane.shadow),
            offset: point(px(0.), px(pane.shadow_y)),
            blur_radius: px(pane.shadow_blur),
            spread_radius: px(0.),
            inset: false,
        }]
    })
}

pub(super) fn card_rim(radius: f32) -> Option<Div> {
    let pane = pane()?;
    let light = PIECES.with_borrow(|p| p.light);
    let (_, side) = rim(pane, light);
    let layer = || div().absolute().top_0().left_0().size_full();
    let shine = gpui::white().opacity(pane.specular);
    let half = |angle: f32| {
        div().flex_1().h_full().bg(gpui::linear_gradient(
            angle,
            gpui::linear_color_stop(shine.opacity(0.), 0.),
            gpui::linear_color_stop(shine, 1.),
        ))
    };
    Some(
        layer()
            .child(
                layer()
                    .rounded(px(radius))
                    .border(px(pane.rim_width))
                    .border_color(side),
            )
            .when(pane.specular > 0., |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(radius))
                        .right(px(radius))
                        .h(px(pane.rim_width))
                        .flex()
                        .child(half(90.))
                        .child(half(270.)),
                )
            }),
    )
}



#[cfg(test)]
mod tests {
    use super::*;
    use horizon_theme::style::{FROSTED, LIQUID};

    #[test]
    fn the_edge_bends_towards_the_middle_and_the_middle_stays() {
        let window = (0., 1000.);
        let plate = (200., 400.);
        let (start, length) = bent(window, plate, 10.);
        let shown = |at: f32| (at - start) / length * 1000.;
        assert!((shown(400.) - 400.).abs() < 0.01);
        assert!((shown(200.) - 210.).abs() < 0.01);
        assert!((shown(600.) - 590.).abs() < 0.01);
        assert!(start <= 0. && start + length >= 1000.);
    }

    #[test]
    fn no_backdrop_is_past_the_colour_the_contrast_is_checked_against() {
        set_pane(None);
        assert!(!styled() && sheet().is_none() && frame_back().is_none());
        let look = Glass::default_look();
        for (value, light) in [(1., false), (0., true)] {
            let behind = Backdrop::from_texels(&[[value; 3]; 12], 4, 3, 4., 6., false);
            let image = build(&behind, &look, light, Layer::Bare, (16., 12.));
            let worst = worst_behind(!light) as u8;
            let texel = image.as_bytes(0).expect("one frame")[0];
            assert!(texel.abs_diff(worst) <= 1, "{texel} for {worst}");
        }
        for pane in [&LIQUID, &FROSTED] {
            set_pane(Some(pane));
            assert!(styled() && sheet().is_some() && card_rim(10.).is_some());
        }
        set_pane(None);
    }
}
