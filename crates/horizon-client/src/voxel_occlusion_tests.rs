use super::*;
use std::cell::Cell;

fn vertex(pos: [f32; 3]) -> crate::mesher::Vertex {
    crate::mesher::Vertex {
        pos,
        uv: [0.0; 2],
        layer: 0,
        color: u32::MAX,
        light: 0,
        normal: [0; 4],
        glint_uv: [0.0; 2],
    }
}

fn bits(bounds: ([f64; 3], [f64; 3])) -> ([u64; 3], [u64; 3]) {
    (bounds.0.map(f64::to_bits), bounds.1.map(f64::to_bits))
}

fn per_vertex_reference(
    camera: [f64; 3],
    vertices: &[crate::mesher::Vertex],
    start: usize,
) -> Option<([f64; 3], [f64; 3])> {
    let points = vertices.get(start..)?;
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    if points.is_empty() {
        return None;
    }
    for vertex in points {
        for axis in 0..3 {
            let value = f64::from(vertex.pos[axis]) + camera[axis];
            if !value.is_finite() {
                return None;
            }
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }
    Some((min.map(|value| value - 0.05), max.map(|value| value + 0.05)))
}

#[test]
fn bounds_match_per_vertex_reference_bit_for_bit() {
    let camera = [12.25, -64.5, 31.75];
    let vertices = [
        vertex([500.0, 500.0, 500.0]),
        vertex([-1.25, 2.5, -0.125]),
        vertex([3.75, -4.5, 1.0]),
        vertex([0.5, 0.25, 8.0]),
    ];
    let actual = Culler::bounds(camera, &vertices, 1).unwrap();
    let expected = per_vertex_reference(camera, &vertices, 1).unwrap();
    assert_eq!(bits(actual), bits(expected));

    let signed_zero_vertices = [vertex([0.0; 3]), vertex([-0.0; 3])];
    let actual = Culler::bounds([0.0; 3], &signed_zero_vertices, 0).unwrap();
    let expected = per_vertex_reference([0.0; 3], &signed_zero_vertices, 0).unwrap();
    assert_eq!(bits(actual), bits(expected));
}

#[test]
fn bounds_fail_open_for_empty_and_non_finite_geometry() {
    assert_eq!(Culler::bounds([0.0; 3], &[], 0), None);
    assert_eq!(Culler::bounds([0.0; 3], &[vertex([1.0; 3])], 1), None);

    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            Culler::bounds([0.0; 3], &[vertex([value, 0.0, 0.0])], 0),
            None
        );
    }
    assert_eq!(
        Culler::bounds(
            [0.0; 3],
            &[vertex([1.0; 3]), vertex([0.0, f32::NAN, 0.0])],
            0
        ),
        None
    );

    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            Culler::bounds([value, 0.0, 0.0], &[vertex([1.0; 3])], 0),
            None
        );
    }
}

#[test]
fn bounds_handle_a_single_vertex_and_nonzero_start() {
    let vertices = [vertex([-100.0; 3]), vertex([1.25, -2.5, 4.0])];
    let actual = Culler::bounds([10.0, 20.0, 30.0], &vertices, 1).unwrap();
    assert_eq!(
        bits(actual),
        bits(([11.2, 17.45, 33.95], [11.3, 17.55, 34.05]))
    );
}

#[test]
fn completed_mesh_culling_preserves_prior_geometry_and_protruding_parts() {
    let prior = vertex([0.0; 3]);
    let body = [vertex([8.0, -1.0, -1.0]), vertex([10.0, 1.0, 1.0])];
    let wall = |p: [i32; 3]| p[0] == 4 && (-1..=0).contains(&p[1]);
    let mut hidden = vec![prior];
    hidden.extend(body);
    assert!(Culler::new([0.0; 3], 1_000).cull_vertices(&mut hidden, 1, wall));
    assert_eq!(hidden.len(), 1);
    assert_eq!(hidden[0].pos, prior.pos);

    // A held item or animated part beyond the wall keeps the whole model.
    let mut exposed = vec![prior];
    exposed.extend(body);
    exposed.push(vertex([8.0, 5.0, 0.0]));
    let before = exposed.clone();
    assert!(!Culler::new([0.0; 3], 1_000).cull_vertices(&mut exposed, 1, wall));
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&exposed),
        bytemuck::cast_slice::<_, u8>(&before)
    );
    assert!(!Culler::new([0.0; 3], 0).cull_vertices(&mut exposed, 1, |_| panic!()));
}

#[test]
fn opaque_walls_hide_bounds_in_all_directions() {
    for axis in 0..3 {
        for sign in [-1.0, 1.0] {
            let mut min = [-2.0; 3];
            let mut max = [2.0; 3];
            min[axis] = if sign > 0.0 { 8.0 } else { -10.0 };
            max[axis] = if sign > 0.0 { 10.0 } else { -8.0 };
            let wall = if sign > 0.0 { 4 } else { -5 };
            assert!(Culler::new([0.0; 3], 1_000).occluded(min, max, |p| p[axis] == wall));
        }
    }
}

#[test]
fn windows_slits_and_partial_walls_stay_visible() {
    let min = [8.0, -4.0, -4.0];
    let max = [10.0, 4.0, 4.0];
    for opening in 0..3 {
        assert!(!Culler::new([0.0; 3], 1_000).occluded(min, max, |p| {
            p[0] == 4
                && match opening {
                    0 => !(p[1] == 1 && p[2] == 1),
                    1 => p[1] != 1,
                    _ => p[1] < 0,
                }
        }));
    }
    assert!(!Culler::new([0.0; 3], 1_000).occluded(min, max, |_| false));
}

#[test]
fn budgets_are_shared_and_exhaustion_fails_open() {
    let culler = Culler::new([0.0; 3], 3);
    let calls = Cell::new(0);
    for _ in 0..2 {
        assert!(!culler.occluded([8.0; 3], [10.0; 3], |_| {
            calls.set(calls.get() + 1);
            false
        }));
    }
    assert_eq!(calls.get(), 3);
    assert!(!Culler::new([0.0; 3], 0).occluded([8.0; 3], [10.0; 3], |_| panic!()));
    // This plane projects to four cells: four lookups prove it covered, while a
    // budget of one runs out first.
    assert!(Culler::new([0.0; 3], 4).occluded([8.0, -4.0, -4.0], [10.0, 4.0, 4.0], |_| true));
    assert!(!Culler::new([0.0; 3], 1).occluded([8.0, -4.0, -4.0], [10.0, 4.0, 4.0], |_| true));
}

#[test]
fn camera_inside_invalid_and_target_crossing_wall_stay_visible() {
    let culler = Culler::new([0.0; 3], 1_000);
    assert!(!culler.occluded([-1.0; 3], [1.0; 3], |_| panic!()));
    assert!(!culler.occluded([f64::NAN; 3], [1.0; 3], |_| panic!()));
    assert!(!culler.occluded([2.0; 3], [1.0; 3], |_| panic!()));
    assert!(!culler.occluded([4.0, -1.0, -1.0], [8.0, 1.0, 1.0], |p| p[0] == 4));
    assert!(!Culler::new([f64::INFINITY; 3], 1_000).occluded([8.0; 3], [10.0; 3], |_| panic!()));
    assert!(!Culler::new([f64::MAX; 3], 1_000).occluded([-f64::MAX; 3], [-1.0; 3], |_| panic!()));
}

#[test]
fn bounds_hidden_within_reach_stay_hidden_from_every_camera_in_it() {
    const REACH: f64 = 0.375;
    let mut seed = 0x9e37_79b9_u64;
    let mut random = |lo: f64, hi: f64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        lo + (hi - lo) * ((seed >> 33) as f64 / f64::from(1_u32 << 31))
    };
    let (mut proven, mut only_from_here) = (0, 0);
    for round in 0..4_000 {
        let axis = round % 3;
        let sign = if round % 2 == 0 { 1.0 } else { -1.0 };
        let layer = if sign > 0.0 { 2 } else { -3 };
        let edge = std::array::from_fn::<_, 4, _>(|_| random(1.0, 4.0) as i32);
        let hole = [random(-4.0, 4.0) as i32, random(-4.0, 4.0) as i32];
        let across = [(axis + 1) % 3, (axis + 2) % 3];
        let solid = |p: [i32; 3]| {
            let [u, v] = across.map(|a| p[a]);
            p[axis] == layer
                && (-edge[0]..edge[1]).contains(&u)
                && (-edge[2]..edge[3]).contains(&v)
                && [u, v] != hole
        };
        let camera = [0; 3].map(|_| random(-1.0, 1.0));
        let center: [f64; 3] = std::array::from_fn(|a| {
            if a == axis {
                sign * random(6.0, 40.0)
            } else {
                random(-8.0, 8.0)
            }
        });
        let half = [0; 3].map(|_| random(0.1, 1.5));
        let min = std::array::from_fn(|a| center[a] - half[a]);
        let max = std::array::from_fn(|a| center[a] + half[a]);
        let mut budget = 8_192;
        if !Culler::occluded_with_budget(camera, REACH, &mut budget, min, max, solid) {
            only_from_here += usize::from(Culler::new(camera, 8_192).occluded(min, max, solid));
            continue;
        }
        proven += 1;
        for eye in 0..27 {
            let from: [f64; 3] = std::array::from_fn(|a| {
                camera[a] + REACH * f64::from(eye / 3_i32.pow(a as u32) % 3 - 1)
            });
            for point in 0..125 {
                let to: [f64; 3] = std::array::from_fn(|a| {
                    let step = f64::from(point / 5_i32.pow(a as u32) % 5) / 4.0;
                    min[a] + step * (max[a] - min[a])
                });
                let t = (f64::from(layer) + 0.5 - from[axis]) / (to[axis] - from[axis]);
                let mut hit = [0; 3];
                hit[axis] = layer;
                for a in across {
                    hit[a] = (from[a] + t * (to[a] - from[a])).floor() as i32;
                }
                assert!(solid(hit), "round {round}: {from:?} sees {to:?}");
            }
        }
    }
    assert!(
        proven > 100 && only_from_here > 100,
        "{proven} {only_from_here}"
    );
}
