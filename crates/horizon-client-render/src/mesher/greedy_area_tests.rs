use super::{OPAQUE_LAYER, SectionMesh, TerrainVertex, fluid_records, packed};

type Cell = [u32; 28];

fn unit_cells(quad: &[TerrainVertex; 4], uv: [[f32; 2]; 4], cells: &mut Vec<Cell>) {
    let axis = (0..3)
        .find(|&a| quad.iter().all(|v| v.pos[a] == quad[0].pos[a]))
        .unwrap();
    let across = [(axis + 1) % 3, (axis + 2) % 3];
    let least = across.map(|a| quad.iter().map(|v| v.pos[a]).fold(f32::MAX, f32::min));
    let most = across.map(|a| quad.iter().map(|v| v.pos[a]).fold(f32::MIN, f32::max));
    let size = [most[0] - least[0], most[1] - least[1]];
    let steps: [[u32; 2]; 4] = std::array::from_fn(|c| {
        std::array::from_fn(|k| u32::from(quad[c].pos[across[k]] != least[k]))
    });
    let uv_at = |step: [u32; 2]| uv[steps.iter().position(|&s| s == step).unwrap()];
    let [zero, along_u, along_w] = [uv_at([0, 0]), uv_at([1, 0]), uv_at([0, 1])];
    for u in 0..size[0] as u32 {
        for w in 0..size[1] as u32 {
            let texture: [[f32; 2]; 4] = steps.map(|[du, dw]| {
                std::array::from_fn(|k| {
                    zero[k]
                        + (along_u[k] - zero[k]) * (u + du) as f32 / size[0]
                        + (along_w[k] - zero[k]) * (w + dw) as f32 / size[1]
                })
            });
            let first: [f32; 2] =
                std::array::from_fn(|k| texture.iter().map(|t| t[k]).fold(f32::MAX, f32::min));
            let mut cell = [0; 28];
            cell[..4].copy_from_slice(&[
                axis as u32,
                quad[0].pos[axis].to_bits(),
                least[0] as u32 + u,
                least[1] as u32 + w,
            ]);
            for (c, to) in cell[4..].as_chunks_mut::<6>().0.iter_mut().enumerate() {
                *to = [
                    steps[c][0] | steps[c][1] << 1,
                    ((texture[c][0] - first[0]) * 32.0).round() as u32,
                    ((texture[c][1] - first[1]) * 32.0).round() as u32,
                    u32::from(quad[c].layer),
                    u32::from(quad[c].light),
                    quad[c].color,
                ];
            }
            cells.push(cell);
        }
    }
}

fn block_uv(quad: &[TerrainVertex; 4], steps: [f32; 2]) -> [[f32; 2]; 4] {
    quad.map(|v| [f32::from(v.uv[0]) / steps[0], f32::from(v.uv[1]) / steps[1]])
}

fn sorted(mut cells: Vec<Cell>) -> Vec<Cell> {
    cells.sort_unstable();
    cells
}

fn original_cells(vertices: &[TerrainVertex]) -> Vec<Cell> {
    let mut cells = Vec::new();
    for quad in vertices.as_chunks::<4>().0 {
        unit_cells(quad, block_uv(quad, [32768.0; 2]), &mut cells);
    }
    sorted(cells)
}

fn random(state: &mut u32, below: u32) -> u32 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*state >> 16) % below
}

fn solid_face(axis: usize, plane: u32, [u, w]: [u32; 2], turn: u32) -> [TerrainVertex; 4] {
    let mut ring = [[0, 0], [1, 0], [1, 1], [0, 1]];
    if turn & 8 != 0 {
        ring.reverse();
    }
    ring.map(|[du, dw]| {
        let mut pos = [plane as f32; 3];
        pos[(axis + 1) % 3] = (u + du) as f32;
        pos[(axis + 2) % 3] = (w + dw) as f32;
        let [a, b] = if turn & 1 != 0 { [dw, du] } else { [du, dw] };
        TerrainVertex {
            pos,
            uv: [
                ((a ^ (turn >> 1 & 1)) << 15) as u16,
                ((b ^ (turn >> 2 & 1)) << 15) as u16,
            ],
            layer: OPAQUE_LAYER | 1,
            light: 0xF000,
            color: 0xFFFF_FFFF,
        }
    })
}

#[test]
fn merged_solid_faces_cover_the_same_cells_with_the_same_look() {
    let mut state = 7;
    for narrow in [false, true] {
        let mut mesh = SectionMesh::default();
        for axis in 0..3 {
            for turn in 0..16 {
                for u in 0..16 {
                    for w in 0..16 {
                        if random(&mut state, 40) == 0 {
                            continue;
                        }
                        let mut quad = solid_face(axis, turn, [u, w], turn);
                        let patch = u / 5 + w / 6;
                        for v in &mut quad {
                            v.layer += (patch % 2) as u16;
                            v.light = 0x40 * (patch % 3) as u16 | 0x8000;
                            v.color = 0xFF00_0000 | 0x20_2020 * (1 + patch);
                        }
                        if random(&mut state, 40) == 0 {
                            quad[2].light ^= 0x10;
                        }
                        if random(&mut state, 40) == 0 {
                            quad[1].color ^= 0x03_0303;
                        }
                        mesh.solid.extend_from_slice(&quad);
                        mesh.solid_tints.push(packed::WHITE);
                    }
                }
            }
        }
        let want = original_cells(&mesh.solid);
        let quads = mesh.solid.len() / 4;
        mesh.greedy_merge_solid_inner(narrow);
        assert!(mesh.solid.len() / 4 < quads / 2, "{narrow}");
        assert_eq!(mesh.solid_greedy.len(), mesh.solid.len() / 4);
        let mut cells = Vec::new();
        for (quad, &[u, w]) in mesh
            .solid
            .as_chunks::<4>()
            .0
            .iter()
            .zip(&mesh.solid_greedy)
        {
            if [u, w] == [1, 1] {
                unit_cells(quad, block_uv(quad, [32768.0; 2]), &mut cells);
                continue;
            }
            let words = packed::pack_quad_with_size(quad, packed::WHITE, u, w).unwrap();
            let quad = std::array::from_fn(|c| packed::packed_vertex(&words, c));
            let [u, w] = [u, w].map(|n| 32768.0 / f32::from(n));
            let steps = if words[5] & 1 << 25 != 0 {
                [w, u]
            } else {
                [u, w]
            };
            unit_cells(&quad, block_uv(&quad, steps), &mut cells);
        }
        assert!(sorted(cells) == want, "{narrow}");
    }
}

fn water([x, z]: [u16; 2], back: bool, light: u16, color: u32) -> [TerrainVertex; 4] {
    let corner = |dx: u16, dz: u16| TerrainVertex {
        pos: [
            f32::from(x + dx),
            14.0 + 0.888_888_9 - 0.001,
            f32::from(z + dz),
        ],
        uv: [dx << 15, dz << 15],
        layer: 3,
        light,
        color,
    };
    let [a, b, c, d] = [corner(0, 0), corner(0, 1), corner(1, 1), corner(1, 0)];
    if back { [a, d, c, b] } else { [a, b, c, d] }
}

fn lake() -> Vec<TerrainVertex> {
    let mut state = 11;
    let mut vertices = Vec::new();
    for z in 0..16u16 {
        for x in 0..16u16 {
            if random(&mut state, 20) == 0 {
                continue;
            }
            let color = 0xB4E4_763F ^ u32::from(x / 6 + z / 9);
            let light = 0xF0 | (z / 5) << 12;
            vertices.extend(water([x, z], false, light, color));
            if x > 2 {
                vertices.extend(water([x, z], true, light, color));
            }
        }
    }
    vertices
}

#[test]
fn merged_water_covers_the_same_cells_with_the_same_look() {
    let vertices = lake();
    let mut out = Vec::new();
    let quads = fluid_records::pack_merged(&vertices, &mut out) as usize;
    assert!(quads > 0 && quads < vertices.len() / 8, "{quads}");
    assert!(out.len() < vertices.len());
    let words: &[u32] = bytemuck::cast_slice(&out);
    let mut cells = Vec::new();
    for r in 0..quads {
        let quad = std::array::from_fn(|c| fluid_records::vertex(&out, r, c));
        let steps = if words[2 * r + 1] & fluid_records::GREEDY != 0 {
            32.0
        } else {
            32768.0
        };
        unit_cells(&quad, block_uv(&quad, [steps; 2]), &mut cells);
    }
    assert!(sorted(cells) == original_cells(&vertices));
}

#[test]
fn water_beside_other_see_through_quads_is_not_merged() {
    let mut out = Vec::new();
    let mut glass = lake();
    for v in &mut glass[..4] {
        v.color |= super::FLUID_BIT;
    }
    assert_eq!(fluid_records::pack_merged(&glass, &mut out), 0);
    assert!(out.is_empty());

    let mut stepped = lake();
    for v in &mut stepped[..4] {
        v.pos[1] -= 1.0;
    }
    assert_eq!(fluid_records::pack_merged(&stepped, &mut out), 0);

    let mut twice = lake();
    twice.extend_from_within(..4);
    assert_eq!(fluid_records::pack_merged(&twice, &mut out), 0);
    assert_eq!(fluid_records::pack_merged(&[], &mut out), 0);
    assert!(out.is_empty());
}
