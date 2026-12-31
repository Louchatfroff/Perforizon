//! Hardware mesh shaders, only on request (#17243): when the player or setting enables
//! `HORIZON_MESH_SHADER=1` and the GPU offers what `gfx::meshelium` draws with.

use crate::gfx::meshelium::pipelines::FEATURES;

/// The environment variable name that controls the mesh shader pipeline.
pub const ENV_VAR: &str = "HORIZON_MESH_SHADER";

/// Pure frame-level inputs for [`mesh_frame_allowed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gfx) struct MeshGateInputs {
    pub has_mesh_terrain: bool,
    pub has_eye: bool,
    pub world_warp: bool,
    pub msaa_on: bool,
    pub title: bool,
    pub pack_terrain: bool,
    pub terrain_looks: bool,
    pub has_external: bool,
    pub external_caps: Option<crate::gfx::external::Capabilities>,
    pub has_mirror_plane: bool,
    pub has_shadow_view: bool,
    pub cull_non_hiz_active: bool,
    pub counters_frame: bool,
}

/// Decides whether the current world frame may draw near terrain with `gfx::meshelium`.
pub(in crate::gfx) fn mesh_frame_allowed(inputs: &MeshGateInputs) -> bool {
    let external_ok = !inputs.has_external
        || inputs
            .external_caps
            .is_some_and(|caps| !caps.material && !caps.displacement && !caps.looks);
    // A `shaders/` pack's shadow pass draws the flat lists and needs flat-frame programs, but
    // one of Horizon's own packs with `[shadow]` draws the CPU section lists, which mesh frames
    // still build (`NativeShadow::draw_shadow`).
    let shadow_ok = !inputs.has_shadow_view || inputs.external_caps.is_some_and(|caps| caps.shadow);
    inputs.has_mesh_terrain
        && inputs.has_eye
        // Its region and section boxes are flat, as GPU culling's are.
        && !inputs.world_warp
        && !inputs.msaa_on
        && !inputs.title
        && !inputs.pack_terrain
        && !inputs.terrain_looks
        && external_ok
        // The water mirror draws `self.draws[..solid_draws]`, which leave out the mesh sections.
        && !inputs.has_mirror_plane
        && shadow_ok
        // Explicit non-Hi-Z occlusion A/B modes (`HORIZON_GPU_CULL=shader|early`) time the
        // MDI path.
        && !inputs.cull_non_hiz_active
        && !inputs.counters_frame
}

/// Whether `device` was opened with mesh shaders.
pub(in crate::gfx) fn on(device: &wgpu::Device) -> bool {
    device.features().contains(FEATURES)
}

/// Who turns mesh shaders on (`HORIZON_MESH_SHADER` or `Graphics::terrain_pipeline`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gfx) enum Switch {
    /// `1` / `mesh`: force on when offered by the adapter.
    On,
    /// `auto`: benchmark Mesh Shaders vs MDI on the adapter and keep the faster backend.
    Auto,
    /// `0` / `mdi` / unset (with `Mdi` or `Flat` setting): off (MDI/Flat path).
    Off,
}

/// Resolves the switch from an optional `HORIZON_MESH_SHADER` value and player setting.
pub(in crate::gfx) fn resolve_with(
    var: Option<&std::ffi::OsStr>,
    setting: crate::graphics::TerrainPipelineMode,
) -> Switch {
    match var {
        Some(raw) => match raw.to_str().map(str::trim) {
            Some(v) if v == "1" || v.eq_ignore_ascii_case("mesh") => Switch::On,
            Some(v) if v.eq_ignore_ascii_case("auto") => Switch::Auto,
            Some(v) if v == "0" || v.eq_ignore_ascii_case("mdi") => Switch::Off,
            _ => Switch::Off,
        },
        None => match setting {
            crate::graphics::TerrainPipelineMode::Mesh => Switch::On,
            crate::graphics::TerrainPipelineMode::Auto => Switch::Auto,
            crate::graphics::TerrainPipelineMode::Mdi
            | crate::graphics::TerrainPipelineMode::Flat => Switch::Off,
        },
    }
}

/// Resolves the switch from an optional `HORIZON_MESH_SHADER` value alone (setting = `Mdi`).
#[cfg(test)]
pub(in crate::gfx) fn resolve(var: Option<&std::ffi::OsStr>) -> Switch {
    resolve_with(var, crate::graphics::TerrainPipelineMode::Mdi)
}

/// Reads the current process's switch for mesh shaders with the player's `setting`.
pub(in crate::gfx) fn switch_with(setting: crate::graphics::TerrainPipelineMode) -> Switch {
    resolve_with(std::env::var_os(ENV_VAR).as_deref(), setting)
}

/// Minimum useful mesh dispatch capacity for enabling the terrain mesh pipeline.
///
/// Apple7/Apple8 report only 1,024 workgroups, which can truncate ordinary scenes (#24141):
/// the occlusion passes launch one a region.
pub(in crate::gfx) const MIN_MESH_DISPATCH_WORKGROUPS: u32 = 1 << 16;

/// Most workgroups one 2D mesh dispatch can launch under `limits`: `x` capped by the per-dimension and total limits, `y` by what the total leaves.
pub(in crate::gfx) fn mesh_dispatch_capacity(limits: &wgpu::Limits) -> u64 {
    let max_dim = limits.max_mesh_workgroups_per_dimension.clamp(1, 65_535);
    let max_total = limits.max_mesh_workgroup_total_count.max(1);
    dispatch_capacity(max_dim, max_total)
}

fn dispatch_capacity(max_dim: u32, max_total: u32) -> u64 {
    let wg_x = max_dim.min(max_total);
    u64::from(wg_x) * u64::from(max_dim.min(max_total / wg_x))
}

/// Whether `limits` offer enough capacity to make the mesh pipeline useful.
pub(in crate::gfx) fn dispatch_fits_frame(limits: &wgpu::Limits) -> bool {
    mesh_dispatch_capacity(limits) >= u64::from(MIN_MESH_DISPATCH_WORKGROUPS)
}

/// Computes the adapter offer status for hardware mesh shaders (`MeshPipelineOffer`).
pub(super) fn adapter_offer(adapter: &wgpu::Adapter) -> crate::graphics::MeshPipelineOffer {
    if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        crate::graphics::MeshPipelineOffer::Software
    } else if adapter.features().contains(FEATURES) && dispatch_fits_frame(&adapter.limits()) {
        crate::graphics::MeshPipelineOffer::Offered
    } else {
        crate::graphics::MeshPipelineOffer::Unsupported
    }
}

/// Features to request from `adapter` when wanted (`On` or `Auto`) and offered, while updating
/// the Graphics Settings `MeshPipelineOffer` availability state.
pub(super) fn features_for(
    adapter: &wgpu::Adapter,
    setting: crate::graphics::TerrainPipelineMode,
) -> wgpu::Features {
    let offer = adapter_offer(adapter);
    crate::graphics::offer_mesh_pipeline(offer);
    let mode = switch_with(setting);
    let wanted = mode != Switch::Off && offer == crate::graphics::MeshPipelineOffer::Offered;
    let picked = pick(wanted, adapter.features());
    if mode != Switch::Off {
        let info = adapter.get_info();
        if picked.is_empty() {
            log::warn!(
                "Horizon renderer: mesh shaders requested ({mode:?}), but {} on {:?} cannot use \
                 mesh shaders ({offer:?}); staying on MDI",
                info.name,
                info.backend
            );
        } else {
            log::info!(
                "Horizon renderer: hardware mesh shaders enabled ({mode:?}, {} on {:?})",
                info.name,
                info.backend
            );
        }
    }
    picked
}

/// Returns the mesh shader features if requested and offered, or empty otherwise.
pub(super) fn pick(requested: bool, offered: wgpu::Features) -> wgpu::Features {
    if requested && offered.contains(FEATURES) {
        FEATURES
    } else {
        wgpu::Features::empty()
    }
}

/// The device's opt-in to `features`' experimental ones.
pub(super) fn experimental(features: wgpu::Features) -> wgpu::ExperimentalFeatures {
    if features.contains(FEATURES) || features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) {
        horizon_hdr::experimental_features()
    } else {
        wgpu::ExperimentalFeatures::disabled()
    }
}

/// Bind group layout entries for `terrain.wgsl` `@group(0)` extended with `ShaderStages::MESH`.
pub(in crate::gfx) fn terrain_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = crate::gfx::native_material::terrain_entries();
    for entry in &mut entries {
        entry.visibility |= wgpu::ShaderStages::MESH;
    }
    entries
}

/// Mesh-stage-compatible `@group(0)` layout.
#[cfg(test)]
pub(in crate::gfx) fn group0_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Terrain mesh group 0"),
        entries: &terrain_entries(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_dispatch_must_fit_a_frame() {
        let limits = |dim, total| wgpu::Limits {
            max_mesh_workgroups_per_dimension: dim,
            max_mesh_workgroup_total_count: total,
            ..Default::default()
        };
        // Metal Apple7/Apple8 (M1/M2): 1024 per draw drops all but 1024 slices of a frame (#24141).
        assert_eq!(mesh_dispatch_capacity(&limits(1024, 1024)), 1024);
        assert!(!dispatch_fits_frame(&limits(1024, 1024)));
        // Metal Apple9 (2^20): x = 65 535 (dimension clamp), y = 2^20 / 65 535 = 16.
        assert_eq!(
            mesh_dispatch_capacity(&limits(1 << 20, 1 << 20)),
            65_535 * 16
        );
        assert!(dispatch_fits_frame(&limits(1 << 20, 1 << 20)));
        // Desktop Vulkan/D3D12: 65 535 per dimension, 2^22 total.
        // x = 65 535, y = floor(2^22 / 65 535) = 64.
        assert_eq!(
            mesh_dispatch_capacity(&limits(65_535, 1 << 22)),
            65_535 * 64
        );
        assert!(dispatch_fits_frame(&limits(65_535, 1 << 22)));
        // Total below the dimension limit caps x and leaves one row.
        assert_eq!(mesh_dispatch_capacity(&limits(65_535, 4096)), 4096);
        // A device that reports no mesh limits is treated as one workgroup.
        assert_eq!(mesh_dispatch_capacity(&limits(0, 0)), 1);
    }

    #[test]
    fn mesh_shader_switch_resolution() {
        use crate::graphics::TerrainPipelineMode;
        let os = |v: &str| Some(std::ffi::OsString::from(v));
        assert_eq!(resolve(None), Switch::Off);
        assert_eq!(resolve(os("1").as_deref()), Switch::On);
        assert_eq!(resolve(os("mesh").as_deref()), Switch::On);
        assert_eq!(resolve(os("auto").as_deref()), Switch::Auto);
        assert_eq!(resolve(os("0").as_deref()), Switch::Off);
        assert_eq!(resolve(os("mdi").as_deref()), Switch::Off);
        assert_eq!(resolve(os("true").as_deref()), Switch::Off);
        assert_eq!(resolve(os("").as_deref()), Switch::Off);

        // Player setting applies when env var is unset; env var overrides setting.
        assert_eq!(resolve_with(None, TerrainPipelineMode::Mdi), Switch::Off);
        assert_eq!(resolve_with(None, TerrainPipelineMode::Auto), Switch::Auto);
        assert_eq!(resolve_with(None, TerrainPipelineMode::Mesh), Switch::On);
        assert_eq!(
            resolve_with(os("0").as_deref(), TerrainPipelineMode::Mesh),
            Switch::Off
        );
        assert_eq!(
            resolve_with(os("1").as_deref(), TerrainPipelineMode::Mdi),
            Switch::On
        );
    }

    #[test]
    fn mesh_shader_only_when_asked_and_offered() {
        let all = wgpu::Features::all();
        assert_eq!(pick(true, all), FEATURES);
        assert!(pick(false, all).is_empty());
        assert!(pick(true, all - FEATURES).is_empty());
        assert!(!experimental(wgpu::Features::empty()).is_enabled());
        assert!(experimental(FEATURES).is_enabled());
    }

    #[test]
    fn mesh_frame_allowed_truth_table() {
        use crate::gfx::external::Capabilities;

        let base = MeshGateInputs {
            has_mesh_terrain: true,
            has_eye: true,
            world_warp: false,
            msaa_on: false,
            title: false,
            pack_terrain: false,
            terrain_looks: false,
            has_external: false,
            external_caps: None,
            has_mirror_plane: false,
            has_shadow_view: false,
            cull_non_hiz_active: false,
            counters_frame: false,
        };
        let pack = |caps: Capabilities, has_shadow_view: bool| MeshGateInputs {
            has_external: true,
            external_caps: Some(caps),
            has_shadow_view,
            ..base
        };
        assert!(mesh_frame_allowed(&base));
        let sky = Capabilities {
            replaces_sky: true,
            tone_curve: true,
            ..Default::default()
        };
        assert!(mesh_frame_allowed(&pack(sky, false)));
        let shadow = Capabilities {
            shadow: true,
            ..Default::default()
        };
        assert!(mesh_frame_allowed(&pack(shadow, true)));

        let blocked: &[fn(&mut MeshGateInputs)] = &[
            |g| g.has_mesh_terrain = false,
            |g| g.has_eye = false,
            |g| g.world_warp = true,
            |g| g.msaa_on = true,
            |g| g.title = true,
            |g| g.pack_terrain = true,
            |g| g.terrain_looks = true,
            |g| g.has_external = true,
            |g| g.has_mirror_plane = true,
            |g| g.has_shadow_view = true,
            |g| g.cull_non_hiz_active = true,
            |g| g.counters_frame = true,
        ];
        for (case, mutate) in blocked.iter().enumerate() {
            let mut inputs = base;
            mutate(&mut inputs);
            assert!(!mesh_frame_allowed(&inputs), "case {case}");
        }
        let blocked_caps: &[fn(&mut Capabilities)] = &[
            |c| c.material = true,
            |c| c.displacement = true,
            |c| c.looks = true,
        ];
        for (case, mutate) in blocked_caps.iter().enumerate() {
            let mut caps = Capabilities::default();
            mutate(&mut caps);
            assert!(!mesh_frame_allowed(&pack(caps, false)), "pack case {case}");
        }
    }
}
