use super::super::opaque_ice_tests::{Fixture, fixture};
use super::super::*;
use super::greedy_mesher::{BinarySweepState, FaceMask, GreedyQuad, binary_keyed_sweep, index};
use super::lighting::{sample_single_corner, tile_position};
use super::section_compiler::{compute_skirt_mask, fill_corners};
use super::{record, sprite_support::check_vertex};
use crate::chunk::Light;
use horizon_assets::model::Direction as D;
use std::collections::BTreeMap;



fn sweep(face: usize, cells: &[([usize; 3], u32, u32)]) -> Vec<GreedyQuad> {
    let mut blocks = vec![0; 4096];
    let mut masks = [FaceMask::EMPTY; 6];
    let mut keys: [Vec<u32>; 6] = std::array::from_fn(|_| vec![0; 4096]);
    for &([x, y, z], state, key) in cells {
        let i = index(x, y, z);
        blocks[i] = state;
        masks[face].set(i);
        keys[face][i] = key;
    }
    let mut out = Vec::new();
    binary_keyed_sweep(
        &blocks,
        &masks,
        &keys,
        &mut BinarySweepState::default(),
        &mut out,
    );
    out
}



fn quad(face: u8, [x, y, z]: [u8; 3], width: u8, height: u8, state: u32) -> GreedyQuad {
    GreedyQuad {
        face,
        x,
        y,
        z,
        width,
        height,
        state,
    }
}



#[test]
fn up_faces_run_along_x_then_z() {
    let cells: Vec<_> = (2..5)
        .flat_map(|x| (7..9).map(move |z| ([x, 5, z], 9, 0)))
        .collect();
    assert_eq!(sweep(1, &cells), [quad(1, [2, 5, 7], 3, 2, 9)]);
}



#[test]
fn west_faces_run_along_z_then_y() {
    let cells: Vec<_> = (3..6)
        .flat_map(|z| (0..2).map(move |y| ([4, y, z], 9, 0)))
        .collect();
    assert_eq!(sweep(4, &cells), [quad(4, [4, 0, 3], 3, 2, 9)]);
}



#[test]
fn a_wide_row_over_a_short_one_keeps_its_width() {
    let cells: Vec<_> = [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1)]
        .map(|(x, y)| ([x, y, 3], 9, 0))
        .to_vec();
    assert_eq!(
        sweep(3, &cells),
        [quad(3, [0, 0, 3], 3, 1, 9), quad(3, [0, 1, 3], 2, 1, 9)]
    );
}



#[test]
fn a_short_row_grows_into_a_wide_one() {
    let cells: Vec<_> = [(0, 0), (1, 0), (0, 1), (1, 1), (2, 1)]
        .map(|(x, y)| ([x, y, 3], 9, 0))
        .to_vec();
    assert_eq!(
        sweep(2, &cells),
        [quad(2, [0, 0, 3], 2, 2, 9), quad(2, [2, 1, 3], 1, 1, 9)]
    );
}



#[test]
fn other_keys_and_other_states_stay_apart_in_order_of_first_sight() {
    let cells = [
        ([0, 0, 0], 9, 1),
        ([1, 0, 0], 9, 2),
        ([2, 0, 0], 9, 1),
        ([3, 0, 0], 8, 1),
        ([4, 0, 0], 8, 1),
    ];
    assert_eq!(
        sweep(0, &cells),
        [
            quad(0, [0, 0, 0], 1, 1, 9),
            quad(0, [2, 0, 0], 1, 1, 9),
            quad(0, [1, 0, 0], 1, 1, 9),
            quad(0, [3, 0, 0], 2, 1, 8),
        ]
    );
}



#[test]
fn a_whole_slice_is_one_quad_and_256_keys_are_256_quads() {
    let slice = |key: fn(usize) -> u32| -> Vec<_> {
        (0..256)
            .map(|i| ([15, i >> 4, i & 15], 9, key(i)))
            .collect()
    };
    assert_eq!(sweep(5, &slice(|_| 7)), [quad(5, [15, 0, 0], 16, 16, 9)]);
    assert_eq!(sweep(5, &slice(|i| i as u32)).len(), 256);
}



#[test]
fn quads_cover_each_visible_face_once_with_its_own_state_and_key() {
    let mut seed = 0x2545_F491u32;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    for face in 0..6 {
        let mut cells = Vec::new();
        for i in 0..4096usize {
            if next(5) != 0 {
                cells.push(([i & 15, i >> 8, i >> 4 & 15], 1 + next(2), next(2)));
            }
        }
        let want: BTreeMap<_, _> = cells.iter().map(|&(p, s, k)| (p, (s, k))).collect();
        let quads = sweep(face, &cells);
        assert!(quads.len() < cells.len());
        let mut seen = BTreeMap::new();
        for q in &quads {
            let mut key = None;
            for v in 0..q.height {
                for u in 0..q.width {
                    let at = tile_position(
                        D::ALL[face],
                        [q.x, q.y, q.z].map(i32::from),
                        i32::from(u),
                        i32::from(v),
                    )
                    .map(|c| c as usize);
                    let (state, k) = want[&at];
                    assert_eq!(state, q.state);
                    assert_eq!(*key.get_or_insert(k), k);
                    assert!(seen.insert(at, ()).is_none());
                }
            }
        }
        assert_eq!(seen.len(), want.len());
    }
}



#[test]
fn the_skirt_is_on_section_edges_and_where_faces_go_on() {
    let mut visible = FaceMask::EMPTY;
    for x in 0..4 {
        visible.set(index(x, 0, 5));
    }
    assert_eq!(
        compute_skirt_mask(&visible, &quad(1, [0, 0, 5], 4, 1, 9)),
        1
    );
    assert_eq!(
        compute_skirt_mask(&visible, &quad(1, [1, 0, 5], 2, 1, 9)),
        3
    );
    visible.set(index(3, 0, 6));
    assert_eq!(
        compute_skirt_mask(&visible, &quad(1, [0, 0, 5], 4, 1, 9)),
        9
    );
    assert_eq!(
        compute_skirt_mask(&visible, &quad(4, [0, 14, 14], 2, 2, 9)),
        10
    );
}



#[test]
fn only_a_whole_face_with_the_cube_s_own_uv_is_a_corner() {
    assert_eq!(check_vertex([0.0, 1.0, 1.0], [0.0, 1.0], D::Up), Some(2));
    assert_eq!(check_vertex([1.0, 0.0, 0.0], [0.0, 1.0], D::North), Some(2));
    assert_eq!(check_vertex([1.0, 0.0, 0.0], [1.0, 1.0], D::North), None);
    assert_eq!(check_vertex([0.0, 0.0, 1.0], [0.0, 1.0], D::Up), None);
    assert_eq!(check_vertex([0.5, 1.0, 1.0], [0.5, 1.0], D::Up), None);
}



#[test]
fn a_single_corner_is_the_corner_of_the_whole_tile() {
    let mut seed = 0x9E37_79B9u32;
    let mut next = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    let table: Vec<_> = (0..64).map(|_| lighting::AoInfo(next(256) as u8)).collect();
    let pad = Padded {
        blocks: (0..P * P * P).map(|_| next(64)).collect(),
        light: (0..P * P * P)
            .map(|_| [0, 0xF0, next(256) as u8][next(3) as usize])
            .collect(),
    };
    for face in D::ALL {
        let corners = fill_corners(face, [0; 3], 1, 1).map(|p| p.map(|c| c as f32));
        let shape = crate::models::catalog::QuadShape::new(&corners, face);
        let shade = lighting::Shade::of(false, face, true, false);
        for i in 0..4096 {
            let pos = [i & 15, i >> 8, i >> 4 & 15];
            let own = table[pad.blocks[pi(pos[0], pos[1], pos[2])] as usize];
            let whole =
                lighting::ambient_occlusion(&pad, &table, own, pos, &shape, face, true, shade);
            for v in 0..4 {
                let corner = sample_single_corner(&pad, &table[..], pos, face, shade, v);
                let at = (v + 1) & 3;
                assert_eq!(corner.brightness.to_bits(), whole.brightness[at].to_bits());
                assert_eq!(corner.gray, whole.gray[at] as u32);
                assert_eq!(corner.lightmap, whole.coords[at], "{face:?} {pos:?} {v}");
            }
        }
    }
}



type Merged = ([TerrainVertex; 4], [u8; 2], u8, D, [i32; 3]);



fn merged_quads() -> Vec<Merged> {
    let mut quads = Vec::new();
    for face in D::ALL {
        for (n, (at, size)) in [
            ([0, 0, 0], [16, 16]),
            ([3, 5, 7], [4, 2]),
            ([12, 11, 10], [1, 4]),
            ([15, 15, 15], [1, 1]),
        ]
        .into_iter()
        .enumerate()
        {
            let skirt = (n * 5 + face as usize) as u8 & 15;
            let corners = fill_corners(face, at, i32::from(size[0]), i32::from(size[1]));
            let glows = n == 2;
            let vertices = std::array::from_fn(|i| {
                let color = if glows {
                    0xF312_3456
                } else {
                    0xFF00_0000 | 0x01_0203 * (i as u32 + 1)
                };
                TerrainVertex::packed_uv(
                    corners[i].map(|c| c as f32),
                    record::marker(at, face, skirt),
                    0x8123,
                    color,
                    (0x40F0u16).wrapping_add(i as u16 * 0x1000),
                )
            });
            quads.push((vertices, size, skirt, face, at));
        }
    }
    quads
}



#[test]
fn a_merged_record_gives_back_its_corners() {
    for (vertices, size, skirt, face, _) in merged_quads() {
        let words = record::pack(&vertices, size).unwrap();
        let nudge = record::CRACK_SKIRT;
        for (i, want) in vertices.iter().enumerate() {
            let (got, uv) = record::merged_vertex(&words, i);
            assert_eq!(
                (got.layer, got.light, got.color),
                (want.layer, want.light, want.color)
            );
            let moved = (0..3).filter(|&k| got.pos[k] != want.pos[k]);
            assert!(
                moved
                    .clone()
                    .all(|k| (got.pos[k] - want.pos[k]).abs() == nudge)
            );
            assert!(moved.count() <= skirt.count_ones() as usize);
            let local = standard_uv(face, got.pos);
            for k in 0..2 {
                assert_eq!((uv[k] - local[k]).fract(), 0.0);
            }
        }
    }
}



#[test]
fn merged_records_go_through_both_layouts() {
    let quads: Vec<_> = merged_quads()
        .into_iter()
        .filter(|q| q.1 != [1, 1])
        .collect();
    let mut solid = Vec::new();
    let mut greedy = Vec::new();
    let mut tints = Vec::new();
    for (i, q) in quads.iter().enumerate() {
        solid.extend(q.0);
        greedy.push(q.1);
        tints.push(packed::WHITE);
        for k in 0..8 {
            let at = [(i % 16) as i32, k, 3];
            let corners = fill_corners(D::Up, at, 1, 1);
            solid.extend(corners.map(|c| {
                let p = c.map(|c| c as f32);
                let local = std::array::from_fn(|n| p[n] - at[n] as f32);
                let uv = standard_uv(D::Up, local).map(|v| round_to_u16(v * UV_STEPS));
                TerrainVertex::packed_uv(p, uv, 7, 0xFF80_8080, 0xF0)
            }));
            greedy.push([1, 1]);
            tints.push(packed::WHITE);
        }
    }
    let mut layout = Vec::new();
    packed::layout_into_with_greedy(&solid, &tints, &greedy, &mut layout);
    assert_eq!(layout.len(), tints.len().next_multiple_of(4));
    let mut narrowed = layout.clone();
    assert!(narrow::narrow(&mut narrowed, tints.len(), &[]));
    for i in 0..tints.len() {
        assert_eq!(narrow::wide_record(&narrowed, i, false).0, layout[i]);
    }
    for (i, q) in quads.iter().enumerate() {
        assert_eq!(layout[i * 9], record::pack(&q.0, q.1).unwrap());
    }
}



#[test]
fn the_shader_reads_merged_records_as_the_cpu_does() {
    let _gpu = crate::gfx::test_gpu::lock();
    let terrain = include_str!("../../terrain.wgsl");
    let part = |from: &str| {
        let text = &terrain[terrain.find(from).unwrap()..];
        &text[..text.find("\n}\n").unwrap() + 3]
    };
    let source = format!(
        "{}{}
@group(0) @binding(0) var<storage, read> records: array<array<u32, 6>>;
@group(0) @binding(1) var<storage, read_write> corners: array<array<u32, 6>>;
@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let w = records[id.x / 4u];
    let c = merged_corner(vec3(w[0], w[1], w[2]), vec3(w[3], w[4], w[5]), id.x % 4u);
    corners[id.x] = array<u32, 6>(c.p.x, c.p.y, c.p.z, c.r.x, c.r.y, c.r.z);
}}
",
        part("struct ArenaCorner {"),
        part("fn merged_corner(")
    );
    let records: Vec<_> = merged_quads()
        .iter()
        .map(|q| record::pack(&q.0, q.1).unwrap())
        .collect();
    let instance = crate::gfx::test_gpu::instance();
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
        crate::gfx::test_gpu::skip_or_fail("no adapter");
        return;
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    use wgpu::util::DeviceExt;
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&records),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: records.len() as u64 * 96,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(records.len() as u32 * 4, 1, 1);
    }
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &output.slice(..), move |r| {
        tx.send(r.unwrap().to_vec()).unwrap();
    });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = rx.recv().unwrap();
    for (i, got) in bytes.as_chunks::<24>().0.iter().enumerate() {
        let got: [u32; 6] = bytemuck::pod_read_unaligned(got);
        let (want, uv) = record::merged_vertex(&records[i / 4], i % 4);
        assert_eq!([got[0], got[1], got[2]], want.pos.map(f32::to_bits), "{i}");
        let uv = uv.map(|c| (c * 128.0) as u32);
        assert_eq!(got[3], uv[0] | uv[1] << 16, "{i}");
        assert_eq!(got[4], u32::from(want.layer) | u32::from(want.light) << 16);
        assert_eq!(got[5], want.color, "{i}");
    }
}



static AGGRESSIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());



fn mesh(f: &Fixture, chunk: &Chunk, greedy: bool, smooth_lighting: bool) -> SectionMesh {
    mesh_as(f, chunk, greedy, smooth_lighting, false)
}



fn mesh_as(
    f: &Fixture,
    chunk: &Chunk,
    greedy: bool,
    smooth_lighting: bool,
    aggressive: bool,
) -> SectionMesh {
    mesh_for_pack(f, chunk, greedy, smooth_lighting, aggressive, false, &[])
}



fn mesh_for_pack(
    f: &Fixture,
    chunk: &Chunk,
    greedy: bool,
    smooth_lighting: bool,
    aggressive: bool,
    looks: bool,
    translucent_layers: &[bool],
) -> SectionMesh {
    let _guard = AGGRESSIVE.lock().unwrap_or_else(|e| e.into_inner());
    super::set_aggressive_greedy(aggressive);
    let region = [[Some(chunk); 3]; 3];
    let mut mesher = Mesher {
        nether_shading: false,
        shader_pack_lighting: false,
        separate_ao: false,
        shader_pack: false,
        looks,
        assets: &f.assets,
        render: &f.render,
        tables: &f.tables,
        biomes: &f.biomes,
        visibility: f.visibility.clone(),
        zoom: BiomeZoom::new(0),
        blend_radius: 2,
        smooth_lighting,
        cutout_leaves: true,
        opaque_ice: false,
        translucent_layers,
        leaf_culling: LeafCullingMode::Off,
        hidden_states: &[],
        part_tables: Default::default(),
        model_data: &[],
    };
    let mut scratch = MeshScratch {
        force_greedy: greedy,
        ..Default::default()
    };
    let first = mesher.mesh_reusing(&region, 0, SectionMesh::default(), &mut scratch);
    let again = mesher.mesh_reusing(&region, 0, SectionMesh::default(), &mut scratch);
    super::set_aggressive_greedy(false);
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&first.solid),
        bytemuck::cast_slice::<_, u8>(&again.solid)
    );
    again
}



fn terrain(f: &Fixture) -> Chunk {
    let id = |name: &str| f.assets.registry.default_state(name).unwrap().0;
    let [stone, grass, dirt, planks, log, glow, leaves, torch] = [
        "minecraft:stone",
        "minecraft:grass_block",
        "minecraft:dirt",
        "minecraft:oak_planks",
        "minecraft:oak_log",
        "minecraft:glowstone",
        "minecraft:oak_leaves",
        "minecraft:torch",
    ]
    .map(id);
    let mut chunk = Chunk::empty(0, 0);
    let mut light = [0xF0u8; 4096];
    for x in 0..16 {
        for z in 0..16 {
            let top = 5 + (x / 6 + z / 9) % 3;
            for y in 0..=top {
                let state = match top - y {
                    0 => grass,
                    1 => dirt,
                    _ => stone,
                };
                chunk.set(x, MIN_Y + y, z, state);
                light[index(x as usize, y as usize, z as usize)] = 0;
            }
        }
    }
    for (at, state) in [
        ([3, 9, 3], planks),
        ([4, 9, 3], planks),
        ([4, 10, 3], planks),
        ([8, 9, 3], log),
        ([8, 10, 3], log),
        ([11, 9, 11], glow),
        ([12, 9, 11], glow),
        ([2, 11, 12], leaves),
        ([3, 11, 12], leaves),
        ([13, 9, 2], torch),
    ] {
        chunk.set(at[0], MIN_Y + at[1], at[2], state);
    }
    for i in 0..4096usize {
        let (x, z) = (i & 15, i >> 4 & 15);
        if light[i] != 0 && x > 9 {
            light[i] |= 15usize.saturating_sub(x.abs_diff(13) + z.abs_diff(2)) as u8;
        }
    }
    std::sync::Arc::make_mut(&mut chunk.sections[0]).light = Light::from_slice(&light);
    chunk
}



type Face = ([i32; 3], u8, u16);



fn faces(mesh: &SectionMesh) -> BTreeMap<Face, usize> {
    let mut faces = BTreeMap::new();
    for (i, q) in mesh.solid.as_chunks::<4>().0.iter().enumerate() {
        let size = mesh.solid_greedy.get(i).copied().unwrap_or([1, 1]);
        let [a, b, d] = [0, 1, 3].map(|k| glam::Vec3::from(q[k].pos));
        let normal = (b - a).cross(d - a).normalize();
        let face = D::ALL
            .into_iter()
            .find(|&d| {
                let n = DIRECTIONS[d as usize].1.map(|c| c as f32);
                glam::Vec3::from(n).dot(normal) > 0.99
            })
            .map_or(6, |d| d as u8);
        let lo = q[1..]
            .iter()
            .fold(glam::Vec3::from(q[0].pos), |m, v| m.min(v.pos.into()));
        if face == 6 {
            continue;
        }
        let at = lo.to_array().map(|c| (c * 16.0) as i32);
        for v in 0..i32::from(size[1]) {
            for u in 0..i32::from(size[0]) {
                let tile = tile_position(D::ALL[usize::from(face)], at, u * 16, v * 16);
                *faces.entry((tile, face, q[0].layer)).or_default() += 1;
            }
        }
    }
    faces
}



#[test]
#[ignore = "daily"]
fn a_merged_section_covers_the_faces_of_the_unmerged_one() {
    let f = fixture();
    let chunk = terrain(&f);
    for smooth in [false, true] {
        let plain = mesh(&f, &chunk, false, smooth);
        assert!(plain.solid_greedy.is_empty());
        let count = |mesh: &SectionMesh| mesh.solid.len() / 4;
        let mut counts = vec![count(&plain)];
        for aggressive in [false, true] {
            let mut merged = mesh_as(&f, &chunk, true, smooth, aggressive);
            assert_eq!(faces(&plain), faces(&merged), "{smooth} {aggressive}");
            let quads = count(&merged);
            counts.push(quads);
            merged.sort_solid();
            assert_eq!(count(&merged), quads);
            assert!(!merged.packed.is_empty());
            assert!(merged.solid_greedy.is_empty());
        }
        eprintln!("smooth {smooth}: plain, normal, aggressive {counts:?}");
        assert!(counts[1] * 2 < counts[0]);
        assert!(counts[2] < counts[1]);
    }
}



#[test]
#[ignore = "daily"]
fn single_faces_keep_the_light_and_colour_of_the_plain_mesher() {
    let f = fixture();
    let chunk = terrain(&f);
    let corners = |mesh: &SectionMesh| {
        let mut out = BTreeMap::new();
        for (i, q) in mesh.solid.as_chunks::<4>().0.iter().enumerate() {
            if mesh.solid_greedy.get(i).is_some_and(|&s| s != [1, 1]) {
                continue;
            }
            let mut quad = q.map(|v| (v.pos.map(f32::to_bits), v.light, v.color));
            quad.sort_unstable();
            out.insert((quad.map(|v| v.0), q[0].layer), quad);
        }
        out
    };
    for smooth in [false, true] {
        let plain = corners(&mesh(&f, &chunk, false, smooth));
        let merged = corners(&mesh(&f, &chunk, true, smooth));
        assert!(merged.len() > 10);
        for (at, quad) in &merged {
            assert_eq!(Some(quad), plain.get(at), "smooth {smooth}");
        }
    }
}



#[test]
#[ignore = "daily"]
fn merged_corners_take_the_light_and_colour_of_their_corner_blocks() {
    let f = fixture();
    let chunk = terrain(&f);
    let corner = |v: &TerrainVertex| (v.pos.map(f32::to_bits), v.layer);
    for smooth in [false, true] {
        let mut plain: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for v in &mesh(&f, &chunk, false, smooth).solid {
            plain.entry(corner(v)).or_default().push((v.light, v.color));
        }
        let merged = mesh(&f, &chunk, true, smooth);
        let mut checked = 0;
        for (q, size) in merged
            .solid
            .as_chunks::<4>()
            .0
            .iter()
            .zip(&merged.solid_greedy)
        {
            if *size == [1, 1] {
                continue;
            }
            for v in q {
                assert!(plain[&corner(v)].contains(&(v.light, v.color)));
                checked += 1;
            }
        }
        assert!(checked > 40);
    }
}



fn assert_looks_give_the_colours(mesh: &SectionMesh) {
    assert_eq!(mesh.solid_looks.len() * 4, mesh.solid.len());
    let quads = mesh.solid.as_chunks::<4>().0.iter();
    for (quad, look) in quads.zip(&mesh.solid_looks) {
        let [a, ao] = look.0;
        let shade = SHADES[(a >> 24 & 7) as usize - 1];
        for (i, v) in quad.iter().enumerate() {
            let gray = lighting::scale((ao >> (8 * i) & 255) as i32, shade) as u32;
            for shift in [0, 8, 16] {
                let want = gray * (a >> shift & 255) / 255;
                assert!(want.abs_diff(v.color >> shift & 255) <= 1);
            }
        }
    }
}



#[test]
#[ignore = "daily"]
fn merged_faces_carry_the_looks_of_a_pack() {
    let f = fixture();
    let chunk = terrain(&f);
    for smooth in [false, true] {
        let plain = mesh_for_pack(&f, &chunk, false, smooth, false, true, &[]);
        let without = mesh(&f, &chunk, true, smooth);
        let mut merged = mesh_for_pack(&f, &chunk, true, smooth, false, true, &[]);
        assert_eq!(faces(&plain), faces(&merged));
        assert!(merged.solid.len() * 2 < plain.solid.len());
        eprintln!(
            "smooth {smooth}: plain {}, merged {}, merged with looks {}",
            plain.solid.len() / 4,
            without.solid.len() / 4,
            merged.solid.len() / 4
        );
        merged.sort_solid();
        assert_looks_give_the_colours(&merged);
    }
}



#[test]
#[ignore = "daily"]
fn a_layer_a_pack_makes_translucent_does_not_merge() {
    let f = fixture();
    let chunk = terrain(&f);
    let normal = mesh(&f, &chunk, true, true);
    let layer = normal
        .solid
        .as_chunks::<4>()
        .0
        .iter()
        .zip(&normal.solid_greedy)
        .find(|(_, size)| **size != [1, 1])
        .map(|(q, _)| q[0].layer & !OPAQUE_LAYER)
        .unwrap();
    let mut layers = vec![false; usize::from(layer) + 1];
    layers[usize::from(layer)] = true;
    let plain = mesh_for_pack(&f, &chunk, false, true, false, false, &layers);
    let merged = mesh_for_pack(&f, &chunk, true, true, false, false, &layers);
    assert!(!merged.translucent.is_empty());
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&plain.translucent),
        bytemuck::cast_slice::<_, u8>(&merged.translucent)
    );
    assert_eq!(faces(&plain), faces(&merged));
    assert!(merged.solid.len() < plain.solid.len());
}



#[test]
#[ignore = "daily"]
fn layers_of_a_face_are_cut_alike_where_the_tint_varies() {
    let f = fixture();
    let mut chunk = terrain(&f);
    let grass = f
        .assets
        .registry
        .default_state("minecraft:grass_block")
        .unwrap()
        .0;
    for y in 4..12 {
        for z in 0..16 {
            chunk.set(0, MIN_Y + y, z, grass);
        }
    }
    let [forest, desert] = ["minecraft:forest", "minecraft:desert"].map(|n| f.biomes.id(n));
    let section = std::sync::Arc::make_mut(&mut chunk.sections[0]);
    for i in 0..64 {
        let biome = if i & 15 < 8 { forest } else { desert };
        section.biomes.set(i, u32::from(biome));
    }
    let plain = mesh_for_pack(&f, &chunk, false, true, false, true, &[]);
    for looks in [false, true] {
        let merged = mesh_for_pack(&f, &chunk, true, true, false, looks, &[]);
        assert_eq!(faces(&plain), faces(&merged));
        if looks {
            assert_looks_give_the_colours(&merged);
        }
        let mut cuts: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut tints = std::collections::BTreeSet::new();
        for (i, q) in merged.solid.as_chunks::<4>().0.iter().enumerate() {
            let size = merged.solid_greedy.get(i).copied().unwrap_or([1, 1]);
            let corners = q.map(|v| v.pos.map(f32::to_bits));
            cuts.entry(q[0].layer).or_default().push((corners, size));
            tints.insert(merged.solid_tints[i]);
        }
        assert!(tints.len() > 3, "{tints:x?}");
        let sides: Vec<_> = cuts
            .iter()
            .filter(|(layer, _)| **layer & OPAQUE_LAYER == 0)
            .flat_map(|(_, cuts)| cuts)
            .filter(|cut| cut.1 != [1, 1])
            .collect();
        assert!(!sides.is_empty());
        for side in sides {
            let under = cuts
                .iter()
                .filter(|(layer, cuts)| **layer & OPAQUE_LAYER != 0 && cuts.contains(side));
            assert_eq!(under.count(), 1, "looks {looks}");
        }
    }
}
