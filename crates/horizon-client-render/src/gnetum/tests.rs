use super::*;

fn gnetum(max_fps: u32) -> Gnetum {
    let mut gnetum = Gnetum::default();
    gnetum.configure(&GnetumConfig {
        enabled: true,
        max_fps,
        ..Default::default()
    });
    gnetum.pass = 1;
    gnetum
}

fn frame(resized: bool) -> Frame {
    Frame {
        scene: Scene {
            in_level: true,
            in_screen: false,
            hud_hidden: false,
            visible_toasts: false,
        },
        pose: [2.0, 100.0, 100.0],
        game_time_delta_ticks: 0.5,
        resized,
    }
}

fn draw(gnetum: &mut Gnetum, batch: &mut HudBatch, blend: Blend) -> usize {
    batch.reset(
        [200, 200],
        crate::hud::GuiScale {
            requested: 0,
            unicode: false,
        },
    );
    let mut drawn = 0;
    gnetum.tick(&frame(false));
    gnetum.begin_hud(false);
    for element in 0..4 {
        let Some(route) = gnetum.route(element) else {
            continue;
        };
        drawn += 1;
        let begin = gnetum.begin(route);
        let start = batch.vertices.len();
        batch.quad([[0.0; 2]; 4], [[0.0; 2]; 4], u32::MAX);
        if element == 0 {
            batch.blend_since(start, blend);
        }
        gnetum.end(element, route, begin, start, batch);
    }
    gnetum.finish_hud(batch);
    drawn
}

#[test]
fn the_front_is_shown_only_after_two_whole_cycles() {
    let mut gnetum = gnetum(UNLIMITED_FPS);
    let mut batch = HudBatch::scratch([200, 200]);
    let mut swaps = 0;
    for _ in 0..20 {
        let ready = swaps >= 2;
        let drawn = draw(&mut gnetum, &mut batch, Blend::Alpha);
        let plan = batch.gnetum.as_ref().unwrap();
        assert_eq!(plan.blit, ready);
        assert!(ready || drawn == 4);
        swaps += usize::from(plan.finish == Some(Finish::Swap));
    }
    assert!(swaps > 5);
}

#[test]
fn an_element_that_reads_what_is_under_it_is_no_longer_cached() {
    let mut gnetum = gnetum(UNLIMITED_FPS);
    let mut batch = HudBatch::scratch([200, 200]);
    for _ in 0..20 {
        draw(&mut gnetum, &mut batch, Blend::Invert);
    }
    assert!(gnetum.elements[0].is_uncached());
    assert!(!gnetum.elements[1].is_uncached());
    let plan = batch.gnetum.as_ref().unwrap();
    assert!(plan.blit && plan.direct(0..batch.vertices.len() as u32)[0].start == 0);
}

#[test]
fn passes_share_the_time_of_the_elements() {
    let mut elements: [CachedElement; ELEMENTS.len()] = std::array::from_fn(CachedElement::new);
    for element in &mut elements {
        element.time = [1.0; RECORDED_TIME];
    }
    distributor::resolve(&mut elements, 3);
    assert_eq!(elements[0].pass, 1);
    assert_eq!(elements[ELEMENTS.len() - 1].pass, 3);
    assert!(elements.windows(2).all(|pair| pair[0].pass <= pair[1].pass));
}

#[test]
fn cached_ranges_are_left_out_of_the_frame() {
    let mut plan = Plan::default();
    plan.push(6..12, false);
    plan.push(12..18, false);
    plan.push(24..30, true);
    plan.push(36..42, false);
    assert_eq!(plan.direct(0..48).as_slice(), &[0..6, 18..36, 42..48]);
    assert_eq!(plan.direct(7..10).as_slice(), &[] as &[Range<u32>]);
    assert_eq!(plan.back().collect::<Vec<_>>(), [6..18, 24..30, 36..42]);
}

#[test]
fn a_limit_makes_the_passes_sleep() {
    let mut gnetum = gnetum(60);
    let now = gnetum.now();
    gnetum.fps_counter.reset(now);
    for _ in 0..3 {
        gnetum.next_pass(now, false);
    }
    assert_eq!(gnetum.pass, 0);
    gnetum.next_pass(now + 1_000_000, false);
    assert_eq!(gnetum.pass, 0);
    gnetum.next_pass(now + 17_000_000, false);
    assert_eq!(gnetum.pass, 1);
}
