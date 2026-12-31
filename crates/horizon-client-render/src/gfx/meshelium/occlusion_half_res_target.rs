// SPDX-License-Identifier: LGPL-3.0-only
// Copyright (C) 2026 Ded811
// Translated from Meshelium, https://github.com/ajz811/Meshelium
// commit 8e2fcfc2eaa08f5e54760ce261ef0ee5287e58a7:
//   common/src/main/java/com/deds/meshelium/vk/OcclusionHalfResTarget.java
//   common/src/main/java/com/deds/meshelium/vk/TerrainOcclusion.java

use super::pipelines::{DEPTH_FORMAT, DownsamplePipeline};
use crate::gfx::frame_targets;
use glam::Mat4;



const OCC_NEAR: f64 = 0.05;
const OCC_NEAR_SLACK: f32 = 0.05;
const INFLATE_PIXELS: f32 = 2.8284;
const CANONICAL_EPSILON: f32 = 1.0e-5;
const RIGID_EPS: f64 = 1.0e-4;
const ORTHO_EPS: f64 = 1.0e-4;
const TRANSLATE_MAX: f64 = 0.25;



#[derive(Clone, Copy)]
pub struct HalfResView {
    pub drawn: Mat4,
    pub pre_bob: Mat4,
    pub model_view: Mat4,
}



pub struct OcclusionHalfResTarget {
    device: wgpu::Device,
    downsample: DownsamplePipeline,
    depth_view: Option<wgpu::TextureView>,
    source: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    src_size: [u32; 2],
    inflate_k: f32,
    near_r: f32,
    arm_warned: bool,
}



impl OcclusionHalfResTarget {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            downsample: DownsamplePipeline::new(device),
            device: device.clone(),
            depth_view: None,
            source: None,
            src_size: [0; 2],
            inflate_k: 0.0,
            near_r: 0.0,
            arm_warned: false,
        }
    }



    pub fn inflate_k(&self) -> f32 {
        self.inflate_k
    }



    pub fn near_r(&self) -> f32 {
        self.near_r
    }



    pub fn ensure(&mut self, src_size: [u32; 2]) -> bool {
        if self.depth_view.is_some() && self.src_size == src_size {
            return true;
        }
        self.depth_view = None;
        self.source = None;
        let [width, height] = half_size(src_size);
        let kind = frame_targets::Kind::OcclusionHalfDepth;
        self.depth_view = frame_targets::made(&self.device, kind, || {
            self.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Meshelium occlusion half depth"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: DEPTH_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        });
        self.src_size = src_size;
        self.depth_view.is_some()
    }



    pub fn arm(&mut self, view: &HalfResView) -> bool {
        match arm_slack(view, half_size(self.src_size)) {
            Ok([inflate_k, near_r]) => {
                self.inflate_k = inflate_k;
                self.near_r = near_r;
                true
            }
            Err(check) => {
                if !self.arm_warned {
                    self.arm_warned = true;
                    log::warn!(
                        "Half-resolution occlusion refused a frame at {check}; \
                         this frame tests its boxes at full resolution"
                    );
                }
                false
            }
        }
    }



    pub fn reads(&self, depth: &wgpu::TextureView) -> bool {
        let texture = depth.texture();
        [texture.width(), texture.height()] == self.src_size
            && texture.sample_count() == 1
            && texture
                .usage()
                .contains(wgpu::TextureUsages::TEXTURE_BINDING)
    }



    pub fn record_downsample(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> Option<wgpu::TextureView> {
        let half = self.depth_view.as_ref()?;
        if self.source.as_ref().is_none_or(|(view, _)| view != depth) {
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Meshelium depth downsample"),
                layout: &self.downsample.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth),
                }],
            });
            self.source = Some((depth.clone(), group));
        }
        let (_, group) = self.source.as_ref()?;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Depth downsample"),
            timestamp_writes,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: half,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.downsample.pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.set_immediates(0, bytemuck::bytes_of(&self.src_size.map(|side| side as i32)));
        pass.draw_mesh_tasks(1, 1, 1);
        drop(pass);
        Some(half.clone())
    }
}



fn half_size(src_size: [u32; 2]) -> [u32; 2] {
    src_size.map(|side| side.div_ceil(2).max(1))
}



fn arm_slack(view: &HalfResView, half: [u32; 2]) -> Result<[f32; 2], &'static str> {
    let HalfResView {
        drawn,
        pre_bob,
        model_view,
    } = view;
    if !drawn.is_finite() {
        return Err("G-1 (the drawn matrix has a non-finite entry)");
    }
    let p = pre_bob.to_cols_array_2d();
    let off = [
        p[0][1], p[0][2], p[0][3], p[1][0], p[1][2], p[1][3], p[2][0], p[2][1], p[3][0], p[3][1],
    ]
    .into_iter()
    .fold(0.0, |worst: f32, entry| {
        if entry.is_nan() {
            f32::INFINITY
        } else {
            worst.max(entry.abs())
        }
    });
    let (p00, p11, p22, p32) = (p[0][0], p[1][1], p[2][2], p[3][2]);
    let canonical = off <= CANONICAL_EPSILON
        && p[3][3].abs() <= CANONICAL_EPSILON
        && (p[2][3] + 1.0).abs() <= CANONICAL_EPSILON
        && p00 > 0.0
        && p11 > 0.0
        && p22 > 0.0
        && p32.abs() > 0.0;
    if !canonical {
        return Err("G1 (the projection is not a canonical perspective)");
    }

    let d = drawn.to_cols_array_2d().map(|col| col.map(f64::from));
    let [p00, p11, p22, p32] = [p00, p11, p22, p32].map(f64::from);
    let linear = [0, 1, 2].map(|col| [d[col][0] / p00, d[col][1] / p11, -d[col][3]]);
    let [tx, ty, tz] = [d[3][0] / p00, d[3][1] / p11, -d[3][3]];
    let bottom = [0, 1, 2, 3]
        .map(|col| (d[col][2] + p22 * d[col][3]) / p32 - f64::from(u8::from(col == 3)))
        .into_iter()
        .fold(0.0, |worst: f64, entry| worst.max(entry.abs()));
    if !(bottom <= RIGID_EPS) {
        return Err("G2 (the recovered transform is projective, not affine)");
    }
    if !(ortho_residual(&linear) <= ORTHO_EPS) {
        return Err("G3 (the recovered transform is not an isometry)");
    }
    let t_norm = (tx * tx + ty * ty + tz * tz).sqrt();
    if !(t_norm <= TRANSLATE_MAX) {
        return Err("G4 (the recovered eye displacement is out of bounds)");
    }

    if !model_view.is_finite() {
        return Err("G5 (the view matrix has a non-finite entry)");
    }
    let m = model_view.to_cols_array_2d().map(|col| col.map(f64::from));
    let origin = [
        m[3][0],
        m[3][1],
        m[3][2],
        m[0][3],
        m[1][3],
        m[2][3],
        m[3][3] - 1.0,
    ]
    .into_iter()
    .fold(0.0, |worst: f64, entry| worst.max(entry.abs()));
    let rotation = [0, 1, 2].map(|col| [m[col][0], m[col][1], m[col][2]]);
    if !(origin <= RIGID_EPS) || !(ortho_residual(&rotation) <= ORTHO_EPS) {
        return Err("G5 (the view matrix is not a rotation about the origin)");
    }

    let scale = (half[0] as f32 * p00 as f32).min(half[1] as f32 * p11 as f32);
    if !(scale > 0.0) {
        return Err("G1 (no half target to scale against)");
    }
    let corner = (1.0 + 1.0 / (p00 * p00) + 1.0 / (p11 * p11)).sqrt();
    Ok([
        INFLATE_PIXELS / scale,
        (OCC_NEAR * corner + t_norm) as f32 + OCC_NEAR_SLACK,
    ])
}



fn ortho_residual(cols: &[[f64; 3]; 3]) -> f64 {
    let dot = |a: usize, b: usize| (0..3).map(|row| cols[a][row] * cols[b][row]).sum::<f64>();
    [
        dot(0, 0) - 1.0,
        dot(1, 1) - 1.0,
        dot(2, 2) - 1.0,
        dot(0, 1),
        dot(0, 2),
        dot(1, 2),
    ]
    .into_iter()
    .fold(0.0, |worst: f64, entry| worst.max(entry.abs()))
}



#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;



    fn view(pose: Mat4) -> HalfResView {
        let pre_bob = Mat4::perspective_rh(70f32.to_radians(), 16.0 / 9.0, 2048.0, 0.05);
        HalfResView {
            drawn: pre_bob * pose,
            pre_bob,
            model_view: Mat4::from_rotation_x(0.4) * Mat4::from_rotation_y(1.3),
        }
    }



    #[test]
    fn view_bobbing_arms_and_widens_the_near_radius() {
        let half = half_size([1921, 1080]);
        assert_eq!(half, [961, 540]);
        let still = arm_slack(&view(Mat4::IDENTITY), half).unwrap();
        let bob = Mat4::from_translation(Vec3::new(0.03, -0.08, 0.0)) * Mat4::from_rotation_z(0.02);
        let bobbed = arm_slack(&view(bob), half).unwrap();
        assert_eq!(still[0], bobbed[0]);
        assert!(still[0] > 0.0 && still[1] > 0.1);
        assert!((bobbed[1] - still[1] - 0.0854).abs() < 1e-3);
    }



    #[test]
    fn other_transforms_are_refused() {
        let half = [960, 540];
        let refused = |view: &HalfResView| arm_slack(view, half).unwrap_err()[..2].to_owned();
        assert_eq!(refused(&view(Mat4::from_scale(Vec3::new(1.0, 1.2, 1.0)))), "G3");
        assert_eq!(refused(&view(Mat4::from_translation(Vec3::X))), "G4");
        let mut moved = view(Mat4::IDENTITY);
        moved.model_view = Mat4::from_translation(Vec3::Y);
        assert_eq!(refused(&moved), "G5");
        let mut flat = view(Mat4::IDENTITY);
        flat.pre_bob = Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.05, 100.0);
        assert_eq!(refused(&flat), "G1");
        let mut broken = view(Mat4::IDENTITY);
        broken.drawn.x_axis.x = f32::NAN;
        assert_eq!(refused(&broken), "G-");
    }
}
