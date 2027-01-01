//! Device-aware choice between MDI and `gfx::meshelium` terrain.
//!
//! Runs a one-time on-device `TIMESTAMP_QUERY` micro-benchmark of the real drawer on a
//! synthetic multi-distance world, and atomically persists the winning profile under
//! `<game_home>/cache/mesh-shader-tune.json` keyed by SHA-256 of adapter/driver/shader
//! revision.

use crate::gfx::meshelium::MeshTerrain;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[path = "mesh_autotune_bench.rs"]
mod bench;

/// Shared wall-clock deadline for optional startup calibration (submissions + readbacks).
const CALIBRATION_TIMEOUT: Duration = Duration::from_secs(10);

/// Environment variable overriding autotuner behavior:
/// - unset / `"auto"`: load cached profile or calibrate on cache miss; the `Auto` terrain
///   pipeline keeps MDI without a measurement
/// - `"default"`: skip calibration and keep the default
/// - `"rebench"`: ignore cached profile, recalibrate, and overwrite cache
/// - `"occlusion"` / `"noocclusion"`: force mesh terrain with or without its occlusion passes
pub const TUNE_ENV_VAR: &str = "HORIZON_MESH_TUNE";

/// Bump whenever mesh shader WGSL or autotuner parameter semantics change so stale
/// cached profiles automatically recalibrate.
pub const SHADER_REVISION: &str = "meshelium-v3";

/// Profile JSON schema version.
pub const PROFILE_VERSION: u32 = 3;

/// Mesh shaders must beat the MDI baseline by at least 5% (`mesh * 100 <= mdi * 95`) for
/// `TerrainPipelineMode::Auto` to switch away from MDI.
const MESH_WIN_THRESHOLD_NUM: u128 = 95;
const MESH_WIN_THRESHOLD_DEN: u128 = 100;

/// Solid-terrain pipeline chosen by the backend-level autotuner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerrainBackend {
    /// Standard per-section multi-draw indirect (MDI) terrain pipeline (`vs_section_opaque`).
    #[default]
    Mdi,
    /// Direct hardware mesh-shader terrain pipeline (`gfx::meshelium`).
    Mesh,
}

impl TerrainBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mdi => "mdi",
            Self::Mesh => "mesh",
        }
    }

    pub fn auto_pick(self) -> crate::graphics::MeshPipelineAutoPick {
        match self {
            Self::Mdi => crate::graphics::MeshPipelineAutoPick::Mdi,
            Self::Mesh => crate::graphics::MeshPipelineAutoPick::Mesh,
        }
    }
}

/// Picks `Mesh` only when it beats the MDI baseline by the 5% hysteresis threshold, which keeps
/// noisy timings from flipping the choice.
pub fn choose_backend(best_mesh_ns: Option<u64>, mdi_baseline_ns: Option<u64>) -> TerrainBackend {
    match (best_mesh_ns, mdi_baseline_ns) {
        (Some(mesh), Some(mdi))
            if mesh > 0
                && u128::from(mesh) * MESH_WIN_THRESHOLD_DEN
                    <= u128::from(mdi) * MESH_WIN_THRESHOLD_NUM =>
        {
            TerrainBackend::Mesh
        }
        _ => TerrainBackend::Mdi,
    }
}

/// Keeps the two-phase occlusion passes when measured faster than drawing every listed section
/// (or when they could not be measured).
pub fn choose_occlusion(on_ns: Option<u64>, off_ns: Option<u64>) -> bool {
    match (on_ns, off_ns) {
        (Some(on), Some(off)) if on > 0 && off > 0 => on < off,
        _ => true,
    }
}

/// What the measurement picks for `gfx::meshelium`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshTuneConfig {
    pub occlusion: bool,
}

impl Default for MeshTuneConfig {
    fn default() -> Self {
        Self { occlusion: true }
    }
}

impl MeshTuneConfig {
    pub fn tag(self) -> &'static str {
        if self.occlusion {
            "occlusion"
        } else {
            "noocclusion"
        }
    }
}

/// Resolution mode parsed from `HORIZON_MESH_TUNE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuneDirective {
    Auto,
    DefaultOnly,
    Rebench,
    Forced(MeshTuneConfig),
}

impl TuneDirective {
    pub fn parse(raw: Option<&str>) -> Self {
        let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Self::Auto;
        };
        match val.to_ascii_lowercase().as_str() {
            "auto" => Self::Auto,
            "default" | "off" | "skip" => Self::DefaultOnly,
            "rebench" | "force" | "bench" => Self::Rebench,
            "occlusion" => Self::Forced(MeshTuneConfig { occlusion: true }),
            "noocclusion" => Self::Forced(MeshTuneConfig { occlusion: false }),
            _ => {
                log::warn!(
                    "Horizon mesh autotune: ignoring invalid {TUNE_ENV_VAR}={val:?} \
                     (expected auto|default|rebench|occlusion|noocclusion)"
                );
                Self::Auto
            }
        }
    }

    pub fn from_env() -> Self {
        Self::parse(std::env::var(TUNE_ENV_VAR).ok().as_deref())
    }
}

/// Median GPU times of the calibration, in nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timings {
    pub mdi: Option<u64>,
    pub mesh: Option<u64>,
    pub occlusion_on: Option<u64>,
    pub occlusion_off: Option<u64>,
}

/// Persisted autotune profile stored at `<game_home>/cache/mesh-shader-tune.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuneProfile {
    pub version: u32,
    pub device_key: String,
    pub adapter_name: String,
    pub winner: MeshTuneConfig,
    pub recommended_backend: TerrainBackend,
    pub timings: Timings,
    pub calibration_ms: u64,
}

/// Computes the deterministic SHA-256 device/driver/shader cache key.
pub fn device_cache_key(info: &wgpu::AdapterInfo, shader_revision: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(info.vendor.to_le_bytes());
    hasher.update(info.device.to_le_bytes());
    hasher.update(info.driver.as_bytes());
    hasher.update([0u8]);
    hasher.update(info.driver_info.as_bytes());
    hasher.update([0u8]);
    hasher.update(format!("{:?}", info.backend).as_bytes());
    hasher.update([0u8]);
    hasher.update(shader_revision.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Default profile cache path inside `game_home` (isolated under `--game-dir` / `HORIZON_HOME`).
pub fn default_cache_path() -> PathBuf {
    crate::logging::game_home()
        .join("cache")
        .join("mesh-shader-tune.json")
}

/// Loads a cached [`TuneProfile`] if it exists, parses cleanly, matches `PROFILE_VERSION`,
/// and matches `expected_key`.
pub fn load_cached_profile(path: &Path, expected_key: &str) -> Option<TuneProfile> {
    let bytes = fs::read(path).ok()?;
    let profile: TuneProfile = serde_json::from_slice(&bytes).ok()?;
    (profile.version == PROFILE_VERSION && profile.device_key == expected_key).then_some(profile)
}

/// Atomically writes `profile` to `path` via an exclusively created sibling temp file ->
/// `sync_all` -> `rename`, removing the staging file if any step fails so concurrent readers
/// never observe a partial profile.
pub fn save_cached_profile(path: &Path, profile: &TuneProfile) -> std::io::Result<()> {
    static NEXT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("mesh-shader-tune.json");
    let pid = std::process::id();
    let data = serde_json::to_vec_pretty(profile)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

    let (tmp_path, mut file) = {
        let mut attempts = 0u32;
        loop {
            let seq = NEXT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(f) => break (candidate, f),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && attempts < 64 => {
                    attempts += 1;
                }
                Err(err) => return Err(err),
            }
        }
    };

    let result = (|| -> std::io::Result<()> {
        file.write_all(&data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

/// What the calibration draws with.
pub(in crate::gfx) struct TuneRequest<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub info: &'a wgpu::AdapterInfo,
    pub device_local_bytes: Option<u64>,
    pub group0: &'a wgpu::BindGroupLayout,
    pub group1: &'a wgpu::BindGroupLayout,
    pub mdi_pipeline: Option<&'a wgpu::RenderPipeline>,
    pub multi_draw: bool,
    pub color_cfg: (wgpu::TextureFormat, bool),
    pub sprite_constants: &'a [(&'a str, f64)],
}

impl TuneRequest<'_> {
    fn terrain(&self, has_hdr: bool, config: MeshTuneConfig) -> Option<MeshTerrain> {
        MeshTerrain::new(
            self.device,
            self.device_local_bytes,
            self.group0,
            self.color_cfg,
            self.sprite_constants,
            has_hdr,
            config,
        )
    }
}

/// Result of resolving the active [`MeshTuneConfig`] and preferred backend at startup.
#[derive(Clone, Debug)]
pub(in crate::gfx) struct TuneOutcome {
    pub config: MeshTuneConfig,
    pub recommended_backend: TerrainBackend,
    pub timings: Timings,
    pub source: &'static str,
}

/// Measurements collected by [`bench::benchmark`].
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::gfx) struct BenchmarkReport {
    pub timings: Timings,
    /// Whether the balanced 3x3 shootout finished all slots before the calibration deadline.
    pub shootout_complete: bool,
}

impl BenchmarkReport {
    /// Whether the backend choice compares two measured backends and may be cached.
    fn comparison_complete(&self, has_mdi: bool) -> bool {
        self.shootout_complete
            && self.timings.mesh.is_some()
            && (!has_mdi || self.timings.mdi.is_some())
    }
}

fn auto_keeps_mdi(mode: super::mesh_shader::Switch, directive: TuneDirective) -> bool {
    mode == super::mesh_shader::Switch::Auto
        && matches!(directive, TuneDirective::Auto | TuneDirective::DefaultOnly)
}



/// The mesh terrain for `mode`, and the backend used, measured or read from the cache.
pub(in crate::gfx) fn new_autotuned(
    req: &TuneRequest<'_>,
    has_hdr: bool,
    mode: super::mesh_shader::Switch,
) -> (Option<MeshTerrain>, Option<TerrainBackend>) {
    if mode == super::mesh_shader::Switch::Off || !super::mesh_shader::on(req.device) {
        return (None, None);
    }
    let directive = TuneDirective::from_env();
    if auto_keeps_mdi(mode, directive) {
        return (None, Some(TerrainBackend::Mdi));
    }
    let outcome = resolve_mesh_tune(req, &default_cache_path(), directive);
    let backend = outcome.recommended_backend;
    if mode == super::mesh_shader::Switch::Auto && backend != TerrainBackend::Mesh {
        log::info!(
            "Horizon terrain autotune: Auto selected {} for {} ({:?}; {}: {:?})",
            backend.as_str(),
            req.info.name,
            req.info.backend,
            outcome.source,
            outcome.timings,
        );
        return (None, Some(backend));
    }
    (req.terrain(has_hdr, outcome.config), Some(backend))
}

/// Resolves the [`MeshTuneConfig`] and [`TerrainBackend`] for the request's device, which has
/// mesh shaders: from `directive`, else the profile cached at `cache_path`, else a benchmark
/// where `TIMESTAMP_QUERY` is enabled, whose complete result is then cached.
fn resolve_mesh_tune(
    req: &TuneRequest<'_>,
    cache_path: &Path,
    directive: TuneDirective,
) -> TuneOutcome {
    let unmeasured = |config, recommended_backend, source| TuneOutcome {
        config,
        recommended_backend,
        timings: Timings::default(),
        source,
    };
    match directive {
        TuneDirective::Forced(cfg) => {
            log::info!("Horizon mesh autotune: using {} (env-override)", cfg.tag());
            return unmeasured(cfg, TerrainBackend::Mesh, "env-override");
        }
        TuneDirective::DefaultOnly => {
            return unmeasured(MeshTuneConfig::default(), TerrainBackend::Mdi, "default");
        }
        TuneDirective::Auto | TuneDirective::Rebench => {}
    }

    let info = req.info;
    let key = device_cache_key(info, SHADER_REVISION);
    if directive == TuneDirective::Auto
        && let Some(profile) = load_cached_profile(cache_path, &key)
    {
        log::info!(
            "Horizon terrain autotune: cache hit {} (backend={}, {:?}) for {} ({:?}, rev \
             {SHADER_REVISION}, calibrated in {} ms)",
            profile.winner.tag(),
            profile.recommended_backend.as_str(),
            profile.timings,
            info.name,
            info.backend,
            profile.calibration_ms
        );
        return TuneOutcome {
            config: profile.winner,
            recommended_backend: profile.recommended_backend,
            timings: profile.timings,
            source: "cache-hit",
        };
    }
    if !req
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY)
    {
        log::info!("Horizon terrain autotune: TIMESTAMP_QUERY unavailable; keeping MDI");
        return unmeasured(
            MeshTuneConfig::default(),
            TerrainBackend::Mdi,
            "no-timestamp-fallback",
        );
    }

    let t0 = Instant::now();
    let report = bench::benchmark(req);
    let calibration_ms = t0.elapsed().as_millis() as u64;
    let timings = report.timings;
    let winner = MeshTuneConfig {
        occlusion: choose_occlusion(timings.occlusion_on, timings.occlusion_off),
    };
    let recommended_backend = choose_backend(timings.mesh, timings.mdi);
    log::info!(
        "Horizon terrain autotune: calibrated in {calibration_ms} ms on {} ({:?}) -> backend={} \
         {} ({timings:?})",
        info.name,
        info.backend,
        recommended_backend.as_str(),
        winner.tag(),
    );
    if report.comparison_complete(req.mdi_pipeline.is_some()) {
        let profile = TuneProfile {
            version: PROFILE_VERSION,
            device_key: key,
            adapter_name: info.name.clone(),
            winner,
            recommended_backend,
            timings,
            calibration_ms,
        };
        if let Err(err) = save_cached_profile(cache_path, &profile) {
            log::warn!(
                "Horizon terrain autotune: failed to save profile cache to {}: {err}",
                cache_path.display()
            );
        }
    } else {
        log::warn!("Horizon terrain autotune: calibration was incomplete; not cached");
    }
    TuneOutcome {
        config: winner,
        recommended_backend,
        timings,
        source: "calibrated",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_adapter(
        vendor: u32,
        device: u32,
        driver_info: &str,
        subgroup_min: u32,
    ) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: "Test GPU".to_owned(),
            vendor,
            device,
            device_type: wgpu::DeviceType::DiscreteGpu,
            device_pci_bus_id: String::new(),
            driver: "TestDriver".to_owned(),
            driver_info: driver_info.to_owned(),
            backend: wgpu::Backend::Vulkan,
            subgroup_min_size: subgroup_min,
            subgroup_max_size: 64,
            transient_saves_memory: Some(false),
            limit_bucket: None,
        }
    }

    #[test]
    fn directives_and_choices() {
        let forced = |occlusion| TuneDirective::Forced(MeshTuneConfig { occlusion });
        for (raw, directive) in [
            (None, TuneDirective::Auto),
            (Some("auto"), TuneDirective::Auto),
            (Some("16,32,nocull"), TuneDirective::Auto),
            (Some("default"), TuneDirective::DefaultOnly),
            (Some("rebench"), TuneDirective::Rebench),
            (Some("Occlusion"), forced(true)),
            (Some("noocclusion"), forced(false)),
        ] {
            assert_eq!(TuneDirective::parse(raw), directive, "{raw:?}");
        }
        use crate::gfx::surface_setup::mesh_shader::Switch;
        assert!(auto_keeps_mdi(Switch::Auto, TuneDirective::Auto));
        assert!(auto_keeps_mdi(Switch::Auto, TuneDirective::DefaultOnly));
        assert!(!auto_keeps_mdi(Switch::Auto, TuneDirective::Rebench));
        assert!(!auto_keeps_mdi(Switch::On, TuneDirective::Auto));
        // 5% hysteresis favoring MDI.
        assert_eq!(choose_backend(Some(950), Some(1_000)), TerrainBackend::Mesh);
        assert_eq!(choose_backend(Some(951), Some(1_000)), TerrainBackend::Mdi);
        assert_eq!(choose_backend(Some(500), None), TerrainBackend::Mdi);
        assert_eq!(choose_backend(None, Some(500)), TerrainBackend::Mdi);
        assert!(choose_occlusion(Some(400), Some(700)));
        assert!(!choose_occlusion(Some(700), Some(700)));
        assert!(choose_occlusion(None, Some(700)));

        let mut report = BenchmarkReport {
            timings: Timings {
                mdi: Some(130),
                mesh: Some(120),
                ..Default::default()
            },
            shootout_complete: true,
        };
        assert!(report.comparison_complete(true));
        report.shootout_complete = false;
        assert!(!report.comparison_complete(true));
        report.shootout_complete = true;
        report.timings.mesh = None;
        assert!(!report.comparison_complete(true));
    }

    #[test]
    fn atomic_profile_cache_round_trip_invalidation_and_corrupt_fallback() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("cache").join("mesh-shader-tune.json");
        let info_a = fake_adapter(0x1002, 0x73df, "26.11.2", 32);
        let info_b = fake_adapter(0x1002, 0x73df, "26.12.0", 32);

        let key_a = device_cache_key(&info_a, SHADER_REVISION);
        let key_b = device_cache_key(&info_b, SHADER_REVISION);
        let key_rev2 = device_cache_key(&info_a, "slice-c-v2");
        assert_ne!(key_a, key_b, "driver_info change must invalidate cache key");
        assert_ne!(
            key_a, key_rev2,
            "shader_revision change must invalidate cache key"
        );

        let winner = MeshTuneConfig { occlusion: false };
        let profile = TuneProfile {
            version: PROFILE_VERSION,
            device_key: key_a.clone(),
            adapter_name: info_a.name.clone(),
            winner,
            recommended_backend: TerrainBackend::Mesh,
            timings: Timings {
                mdi: Some(320_000),
                mesh: Some(250_000),
                occlusion_on: Some(410_000),
                occlusion_off: Some(390_000),
            },
            calibration_ms: 420,
        };
        save_cached_profile(&path, &profile).expect("atomic save");
        let dir_entries: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name())
            .collect();
        assert_eq!(
            dir_entries,
            vec![std::ffi::OsString::from("mesh-shader-tune.json")],
            "atomic save must not leave staging temp files behind"
        );

        let loaded = load_cached_profile(&path, &key_a).expect("cache hit");
        assert_eq!(loaded, profile);
        // A cached "flat" pick from an earlier build is dropped, so it cannot keep a player slow.
        let cached = fs::read_to_string(&path).unwrap();
        let flat = cached.replace(
            r#""recommended_backend": "mesh""#,
            r#""recommended_backend": "flat""#,
        );
        assert_ne!(flat, cached);
        fs::write(&path, flat).unwrap();
        assert!(load_cached_profile(&path, &key_a).is_none());
        fs::write(&path, cached).unwrap();
        assert!(
            load_cached_profile(&path, &key_b).is_none(),
            "mismatched driver_info key must miss"
        );
        assert!(
            load_cached_profile(&path, &key_rev2).is_none(),
            "mismatched shader_revision key must miss"
        );

        // Version mismatch must miss cleanly.
        let mut stale = profile.clone();
        stale.version = PROFILE_VERSION + 99;
        save_cached_profile(&path, &stale).expect("save stale version");
        assert!(load_cached_profile(&path, &key_a).is_none());

        // Corrupt JSON must fall back cleanly without panicking.
        fs::write(&path, b"{not valid json!!!").expect("write corrupt");
        assert!(load_cached_profile(&path, &key_a).is_none());
    }

    const SPRITE_CONSTS: &[(&str, f64)] = &[("SPRITE_ARRAYS", 1.0), ("SPRITE_SPLIT", 2048.0)];
    const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

    fn baseline_pipeline(
        device: &wgpu::Device,
        g0: &wgpu::BindGroupLayout,
        g1: &wgpu::BindGroupLayout,
        [shader_label, layout_label, mdi_label]: [&str; 3],
    ) -> wgpu::RenderPipeline {
        let terrain_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(shader_label),
            source: wgpu::ShaderSource::Wgsl(crate::gfx::terrain_shader().into()),
        });
        let mdi_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(layout_label),
            bind_group_layouts: &[Some(g0), Some(g1)],
            ..Default::default()
        });
        let frame_consts = crate::gfx::linear_blend::frame_constants(COLOR_FORMAT, false);
        let mut plain_consts = Vec::with_capacity(SPRITE_CONSTS.len() + frame_consts.len() + 1);
        plain_consts.extend_from_slice(SPRITE_CONSTS);
        plain_consts.push(("HDR_LIGHTING", 0.0));
        plain_consts.extend_from_slice(&frame_consts);
        let origin_attr = wgpu::vertex_attr_array![5 => Float32x4];
        let mdi_buffers = [
            None,
            Some(wgpu::VertexBufferLayout {
                array_stride: 16,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &origin_attr,
            }),
        ];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(mdi_label),
            layout: Some(&mdi_layout),
            vertex: wgpu::VertexState {
                module: &terrain_mod,
                entry_point: Some("vs_section_opaque"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &plain_consts,
                    ..Default::default()
                },
                buffers: &mdi_buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &terrain_mod,
                entry_point: Some("fs_opaque"),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &plain_consts,
                    ..Default::default()
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    #[test]
    fn mesh_autotune_gpu_calibration_and_cache_reload() {
        let _guard = crate::gfx::test_gpu::lock();
        let Some(adapter) = crate::gfx::test_gpu::adapter() else {
            return;
        };
        let offered = adapter.features();
        if !offered.contains(crate::gfx::meshelium::pipelines::FEATURES)
            || !offered.contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            crate::gfx::test_gpu::skip_or_fail("adapter lacks mesh shaders or TIMESTAMP_QUERY");
            return;
        }
        let features = crate::gfx::meshelium::pipelines::FEATURES
            | wgpu::Features::TIMESTAMP_QUERY
            | (offered
                & (wgpu::Features::MULTI_DRAW_INDIRECT_COUNT
                    | wgpu::Features::INDIRECT_FIRST_INSTANCE
                    | wgpu::Features::PIPELINE_CACHE));
        let Some((device, queue)) = crate::gfx::test_gpu::request_device(
            &adapter,
            &wgpu::DeviceDescriptor {
                label: Some("Mesh autotune GPU test"),
                required_features: features,
                required_limits: adapter.limits(),
                experimental_features: super::super::mesh_shader::experimental(features),
                ..Default::default()
            },
        ) else {
            return;
        };

        let info = adapter.get_info();
        let g0 = super::super::mesh_shader::group0_layout(&device);
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let g1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Mesh autotune test group 1"),
            entries: &[0, 1, crate::gfx::flat::ARENA_BINDING].map(storage),
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let cache_path = dir.path().join("mesh-shader-tune.json");
        let mdi_pipeline = baseline_pipeline(
            &device,
            &g0,
            &g1,
            [
                "Mesh autotune test terrain shader",
                "Mesh autotune test MDI layout",
                "Mesh autotune test per-section MDI pipeline",
            ],
        );
        let req = TuneRequest {
            device: &device,
            queue: &queue,
            info: &info,
            device_local_bytes: None,
            group0: &g0,
            group1: &g1,
            mdi_pipeline: Some(&mdi_pipeline),
            multi_draw: device
                .features()
                .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE),
            color_cfg: (COLOR_FORMAT, false),
            sprite_constants: SPRITE_CONSTS,
        };
        let first = resolve_mesh_tune(&req, &cache_path, TuneDirective::Auto);
        assert_eq!(first.source, "calibrated");
        let Timings {
            mdi,
            mesh,
            occlusion_on,
            occlusion_off,
        } = first.timings;
        for measured in [mdi, mesh, occlusion_on, occlusion_off] {
            assert!(measured.is_some_and(|ns| ns > 0), "{:?}", first.timings);
        }
        assert!(cache_path.exists());
        eprintln!("[mesh_autotune_gpu] adapter={} {first:?}", info.name);

        let second = resolve_mesh_tune(&req, &cache_path, TuneDirective::Auto);
        assert_eq!(second.source, "cache-hit");
        assert_eq!(second.config, first.config);
        assert_eq!(second.recommended_backend, first.recommended_backend);
        assert_eq!(second.timings, first.timings);
    }

    #[test]
    fn bench_sections_are_distinct_and_median_is_valid() {
        let mut places: Vec<_> = bench::sections().map(|(section, _)| section).collect();
        let count = places.len();
        places.sort_unstable();
        places.dedup();
        assert_eq!(places.len(), count);
        assert_eq!(bench::median_u64(&mut []), None);
        assert_eq!(bench::median_u64(&mut [90, 10, 50, 30, 70]), Some(50));
        assert_eq!(bench::median_u64(&mut [400, 100, 300, 200]), Some(300));
    }
}
