use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{
    Control, LOAD_LIMIT, SCENES, SEED, SETTLE, WORLD, fly, hold_scene, mark_world, near, poll,
    replace_world, wait_loaded_with,
};
use crate::control::Request;
use crate::graphics::{Graphics, TerrainPipelineMode};

const PASS_SECONDS: f64 = 6.0;
const PASS_GAP: Duration = Duration::from_millis(700);
const MIN_NOISE: f64 = 0.02;
const BUDGET: Duration = Duration::from_secs(90 * 60);
const WEIGHTS: (f64, f64, f64) = (0.4, 0.4, 0.2);
const TITLE_LIMIT: Duration = Duration::from_secs(180);
const FAR_TERRAIN_LIMIT: Duration = Duration::from_secs(12);
const SCALES: [u32; 5] = [90, 80, 67, 60, 50];

const STEPS: [(&str, &[&str]); 8] = [
    ("terrainPipeline", &["auto", "mdi", "flat", "mesh"]),
    ("gpuCulling", &["false", "true"]),
    ("greedyMeshing", &["false", "true"]),
    ("greedyWater", &["false", "true"]),
    ("entityCulling", &["off", "sync", "async"]),
    ("caveCulling", &["true", "false"]),
    ("presentMode", &["auto", "mailbox"]),
    ("lowLatency", &["off", "queue"]),
];

static RUNNING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);



pub fn precise_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}



pub fn cancel_precise() -> bool {
    let running = precise_running();
    if running {
        CANCEL.store(true, Ordering::SeqCst);
    }
    running
}



fn cancelled() -> Result<(), String> {
    if CANCEL.load(Ordering::SeqCst) {
        Err("cancelled".into())
    } else {
        Ok(())
    }
}



fn in_benchmark_world(status: &Value) -> Result<(), String> {
    cancelled()?;
    if status["world"] == WORLD {
        Ok(())
    } else {
        Err("the benchmark world was closed".into())
    }
}



#[derive(Clone, Copy, Debug, PartialEq)]
struct Fps {
    avg: f64,
    low1: f64,
    low01: f64,
}



fn scene_score(f: Fps) -> f64 {
    WEIGHTS.0 * f.avg + WEIGHTS.1 * f.low1 + WEIGHTS.2 * f.low01
}



fn geometric_mean(values: &[f64]) -> f64 {
    if values.is_empty() || values.iter().any(|v| *v <= 0.0) {
        return 0.0;
    }
    (values.iter().map(|v| v.ln()).sum::<f64>() / values.len() as f64).exp()
}



fn spread(values: &[f64]) -> f64 {
    let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
    if mean <= 0.0 {
        return 0.0;
    }
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    (max - min) / mean
}



#[derive(Clone, Debug, Default)]
struct Run {
    scenes: Vec<Vec<Fps>>,
}

impl Run {
    fn pass_scores(&self) -> Vec<f64> {
        let passes = self.scenes.iter().map(Vec::len).min().unwrap_or(0);
        (0..passes)
            .map(|p| {
                let per_scene: Vec<f64> = self.scenes.iter().map(|s| scene_score(s[p])).collect();
                geometric_mean(&per_scene)
            })
            .collect()
    }
    fn score(&self) -> f64 {
        let p = self.pass_scores();
        p.iter().sum::<f64>() / p.len().max(1) as f64
    }
    fn spread(&self) -> f64 {
        spread(&self.pass_scores())
    }
    fn scene_means(&self) -> Vec<Fps> {
        self.scenes
            .iter()
            .map(|s| {
                let n = s.len().max(1) as f64;
                Fps {
                    avg: s.iter().map(|f| f.avg).sum::<f64>() / n,
                    low1: s.iter().map(|f| f.low1).sum::<f64>() / n,
                    low01: s.iter().map(|f| f.low01).sum::<f64>() / n,
                }
            })
            .collect()
    }
    fn reaches(&self, target_fps: f64) -> bool {
        let mean = |pick: fn(&Fps) -> f64| {
            geometric_mean(&self.scene_means().iter().map(pick).collect::<Vec<_>>())
        };
        mean(|f| f.avg) >= target_fps && mean(|f| f.low1) >= target_fps * 0.5
    }
    fn json(&self) -> Value {
        let scenes: serde_json::Map<String, Value> = SCENES
            .iter()
            .zip(self.scene_means())
            .map(|(s, f)| {
                (
                    s.0.to_owned(),
                    json!({"avg_fps": f.avg, "low_1pct_fps": f.low1, "low_01pct_fps": f.low01}),
                )
            })
            .collect();
        json!({"score": self.score(), "pass_scores": self.pass_scores(), "spread": self.spread(), "scenes": scenes})
    }
}



fn noise(baseline: &Run, incumbent: &Run) -> f64 {
    MIN_NOISE.max(baseline.spread()).max(incumbent.spread())
}



fn beats(candidate: &Run, incumbent: &Run, noise: f64) -> bool {
    candidate.score() > incumbent.score() * (1.0 + noise)
}



#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    key: &'static str,
    now: &'static str,
    others: Vec<&'static str>,
}



pub fn precise_candidates(graphics: &Graphics, dynamic_lights: bool) -> Vec<Candidate> {
    candidates(graphics, |key, value| match (key, value) {
        ("greedyMeshing" | "greedyWater", _) => {
            !dynamic_lights
                && crate::graphics::compact_terrain()
                && graphics.terrain_layout != crate::graphics::TerrainLayoutMode::Wide
        }
        ("gpuCulling", "true") => crate::graphics::gpu_culling_offer().reason().is_none(),
        ("terrainPipeline", "flat") => crate::graphics::flat_pipeline_offered(),
        ("terrainPipeline", "mesh") => {
            graphics.terrain_pipeline == TerrainPipelineMode::Auto
                && crate::graphics::mesh_pipeline_offer().reason().is_none()
        }
        _ => true,
    })
}



fn candidates(graphics: &Graphics, offered: impl Fn(&str, &str) -> bool) -> Vec<Candidate> {
    let text = graphics.serialize();
    STEPS
        .iter()
        .filter_map(|&(key, values)| {
            let (_, set) = text
                .lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| *k == key)?;
            let now = values.iter().copied().find(|v| *v == set)?;
            let others: Vec<_> = values
                .iter()
                .copied()
                .filter(|&v| v != now && offered(key, v))
                .collect();
            (!others.is_empty()).then_some(Candidate { key, now, others })
        })
        .collect()
}



fn apply(control: &Control, key: &str, value: &str) -> Result<(), String> {
    in_benchmark_world(&control.status())?;
    control.call(&format!("graphics {key} {value}")).map(drop)
}



fn half_path(start: [f64; 3], end: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| start[i] + (end[i] - start[i]) / 2.0)
}



fn measure(control: &Control, passes: usize) -> Result<Run, String> {
    let mut run = Run::default();
    for (name, start, end, pitch) in SCENES {
        in_benchmark_world(&control.status())?;
        control.call("time 6000")?;
        hold_scene(control, start, end, pitch)?;
        wait_loaded_with(control, near(start), &mut in_benchmark_world)?;
        let _ = poll(control, FAR_TERRAIN_LIMIT, |s| {
            s["lod"]["sampled_target_tiles"].as_u64() >= s["lod"]["target_tiles"].as_u64()
        });
        thread::sleep(SETTLE);
        let mut scene = Vec::new();
        for _ in 0..passes {
            in_benchmark_world(&control.status())?;
            let half = half_path(start, end);
            let f = fly(
                control,
                name,
                start,
                half,
                PASS_SECONDS,
                pitch,
                &mut Vec::new(),
            )?;
            scene.push(Fps {
                avg: f.avg_fps,
                low1: f.low_1pct_fps,
                low01: f.low_01pct_fps,
            });
            thread::sleep(PASS_GAP);
        }
        run.scenes.push(scene);
    }
    cancelled()?;
    Ok(run)
}



fn to_title(control: &Control) -> Result<(), String> {
    if control.status()["screen"] != "title" {
        control.call("close-world")?;
    }
    poll(control, TITLE_LIMIT, |s| {
        s["screen"] == "title" && !s["renderer"].is_null()
    })
    .map(drop)
    .map_err(|_| "the title screen did not come back".into())
}



struct Running;

impl Drop for Running {
    fn drop(&mut self) {
        CANCEL.store(false, Ordering::SeqCst);
        RUNNING.store(false, Ordering::SeqCst);
    }
}



pub fn precise_autotune(
    requests: Sender<Request>,
    candidates: Vec<Candidate>,
    target_fps: Option<f64>,
    passes: usize,
    game_dir: PathBuf,
) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    CANCEL.store(false, Ordering::SeqCst);
    let running = Running;
    thread::Builder::new()
        .name("horizon-autotune-precise".into())
        .spawn(move || {
            let _running = running;
            let control = Control(requests);
            let done = drive(&control, &candidates, target_fps, passes, &game_dir);
            if control.status()["world"] == WORLD {
                let _ = to_title(&control);
            }
            match done {
                Ok(kept) => {
                    if kept
                        && cancelled().is_ok()
                        && let Err(e) = control.call("autotune --keep")
                    {
                        log::warn!("Horizon: precise auto-tune: {e}");
                    }
                }
                Err(e) => log::warn!("Horizon: precise auto-tune stopped: {e}"),
            }
        })
        .expect("spawn the precise autotune thread");
}



fn drive(
    control: &Control,
    candidates: &[Candidate],
    target_fps: Option<f64>,
    passes: usize,
    game_dir: &Path,
) -> Result<bool, String> {
    let began = Instant::now();
    let notice = |line: String| {
        log::info!("Horizon: precise auto-tune: {line}");
        let _ = control.call(&format!("notice Precise auto-tune: {line}"));
    };
    to_title(control)?;
    cancelled()?;
    replace_world(game_dir)?;
    control.call(&format!("open {WORLD} {SEED} creative"))?;
    mark_world(game_dir)?;
    let opened = poll(control, LOAD_LIMIT, |s| {
        s["world"] == WORLD && !s["player"]["position"].is_null()
    })?;
    in_benchmark_world(&opened)?;
    for line in [
        "command gamerule advance_time false",
        "command gamerule advance_weather false",
        "command weather clear",
    ] {
        control.call(line)?;
    }
    let total: usize = candidates.iter().map(|c| c.others.len()).sum();
    notice(format!(
        "started: {total} candidates, {passes} passes over {} scenes",
        SCENES.len()
    ));
    let baseline = measure(control, passes)?;
    let mut tries = vec![json!({"step": "baseline", "run": baseline.json()})];
    let mut incumbent = baseline.clone();
    let mut chosen: Vec<(&Candidate, &str)> = Vec::new();
    let mut done = 0;
    for candidate in candidates {
        let key = candidate.key;
        let (mut best, mut last) = (candidate.now, candidate.now);
        for &value in &candidate.others {
            if began.elapsed() > BUDGET {
                break;
            }
            done += 1;
            apply(control, key, value)?;
            last = value;
            let run = measure(control, passes)?;
            let margin = noise(&baseline, &incumbent);
            let wins = beats(&run, &incumbent, margin);
            tries.push(json!({"step": format!("{key}={value}"), "run": run.json(), "noise": margin, "kept": wins}));
            notice(format!(
                "{done}/{total} {key}={value}: {:+.1}% (needs {:.1}%){}",
                (run.score() / incumbent.score() - 1.0) * 100.0,
                margin * 100.0,
                if wins { ", kept" } else { "" }
            ));
            if wins {
                best = value;
                incumbent = run;
            }
        }
        if last != best {
            apply(control, key, best)?;
        }
        if best != candidate.now {
            chosen.push((candidate, best));
        }
    }
    let mut reverted = false;
    let mut validation = Value::Null;
    if !chosen.is_empty() {
        notice("comparing the chosen set with your settings".into());
        for (candidate, _) in &chosen {
            apply(control, candidate.key, candidate.now)?;
        }
        let before = measure(control, passes)?;
        for (candidate, value) in &chosen {
            apply(control, candidate.key, value)?;
        }
        let picked = measure(control, passes)?;
        reverted = picked.score() <= before.score();
        validation =
            json!({"before": before.json(), "chosen": picked.json(), "reverted": reverted});
        if reverted {
            for (candidate, _) in &chosen {
                apply(control, candidate.key, candidate.now)?;
            }
            chosen.clear();
            incumbent = before;
            notice("the chosen set did not beat your settings: they stay".into());
        } else {
            incumbent = picked;
        }
    }
    let mut kept: Vec<String> = chosen
        .iter()
        .map(|(c, value)| format!("{}={value}", c.key))
        .collect();
    if let Some(target) = target_fps {
        let current = control.status()["renderer"]["resolution_scale"]
            .as_u64()
            .unwrap_or(100);
        let mut lowered = None;
        for scale in SCALES.into_iter().filter(|s| u64::from(*s) < current) {
            if incumbent.reaches(target) || began.elapsed() > BUDGET {
                break;
            }
            apply(control, "resolutionScale", &scale.to_string())?;
            incumbent = measure(control, passes)?;
            let step = format!("resolutionScale={scale}");
            tries.push(json!({"step": step, "run": incumbent.json()}));
            lowered = Some(step);
        }
        kept.extend(lowered);
    }
    let seconds = began.elapsed().as_secs_f64();
    let report = json!({
        "mode": "precise", "passes": passes, "target_fps": target_fps,
        "weights": {"avg": WEIGHTS.0, "low_1pct": WEIGHTS.1, "low_01pct": WEIGHTS.2},
        "scenes": SCENES.iter().map(|s| s.0).collect::<Vec<_>>(),
        "baseline_spread": baseline.spread(), "kept": kept, "reverted": reverted,
        "validation": validation, "final": incumbent.json(), "seconds": seconds, "tries": tries,
    });
    std::fs::write(
        game_dir.join("autotune.json"),
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    notice(format!(
        "done in {seconds:.0} s; kept {}",
        if kept.is_empty() {
            "your settings".into()
        } else {
            kept.join(", ")
        }
    ));
    Ok(!kept.is_empty())
}



#[cfg(test)]
mod tests {
    use super::*;

    fn run(passes: &[[f64; 4]]) -> Run {
        let mut scenes = vec![Vec::new(); 4];
        for pass in passes {
            for (s, v) in scenes.iter_mut().zip(pass) {
                s.push(Fps {
                    avg: *v,
                    low1: *v,
                    low01: *v,
                });
            }
        }
        Run { scenes }
    }

    #[test]
    fn scene_score_weights_the_lows_and_the_average() {
        let f = Fps {
            avg: 1000.0,
            low1: 500.0,
            low01: 200.0,
        };
        assert!((scene_score(f) - (400.0 + 200.0 + 40.0)).abs() < 1e-9);
    }

    #[test]
    fn geometric_mean_of_known_values() {
        assert!((geometric_mean(&[2.0, 8.0]) - 4.0).abs() < 1e-9);
        assert!((geometric_mean(&[1.0, 10.0, 100.0]) - 10.0).abs() < 1e-9);
        assert_eq!(geometric_mean(&[]), 0.0);
        assert_eq!(geometric_mean(&[5.0, 0.0]), 0.0);
    }

    #[test]
    fn run_score_is_the_mean_over_passes_of_the_geomean_over_scenes() {
        let r = run(&[[2.0, 8.0, 2.0, 8.0], [4.0, 16.0, 4.0, 16.0]]);
        assert_eq!(r.pass_scores().len(), 2);
        assert!((r.score() - (4.0 + 8.0) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn spread_is_range_over_mean() {
        assert!((spread(&[90.0, 100.0, 110.0]) - 0.2).abs() < 1e-9);
        assert_eq!(spread(&[100.0, 100.0]), 0.0);
    }

    #[test]
    fn a_gain_inside_the_baseline_spread_is_not_kept() {
        let base = run(&[[100.0; 4], [90.0; 4], [110.0; 4]]);
        let n = noise(&base, &base);
        assert!((n - 0.2).abs() < 1e-9);
        let better = run(&[[115.0; 4], [110.0; 4], [120.0; 4]]);
        assert!(!beats(&better, &base, n));
        let much = run(&[[130.0; 4], [125.0; 4], [135.0; 4]]);
        assert!(beats(&much, &base, n));
    }

    #[test]
    fn noise_never_drops_below_the_floor() {
        let steady = run(&[[100.0; 4], [100.0; 4], [100.0; 4]]);
        assert_eq!(noise(&steady, &steady), MIN_NOISE);
        let up = run(&[[101.0; 4], [101.0; 4], [101.0; 4]]);
        assert!(!beats(&up, &steady, MIN_NOISE));
        let up = run(&[[103.0; 4], [103.0; 4], [103.0; 4]]);
        assert!(beats(&up, &steady, MIN_NOISE));
    }

    #[test]
    fn a_target_needs_the_average_and_half_of_it_in_the_lows() {
        let r = run(&[[100.0; 4]]);
        assert!(r.reaches(100.0));
        assert!(!r.reaches(101.0));
    }

    #[test]
    fn every_candidate_is_a_graphics_option_that_takes_its_values() {
        for (key, values) in STEPS {
            for value in values {
                let line = format!("{key}:{value}");
                let text = Graphics::parse(&line).serialize();
                assert!(text.lines().any(|l| l == line), "{line}");
            }
        }
        assert_eq!(
            candidates(&Graphics::default(), |_, _| true).len(),
            STEPS.len()
        );
    }

    #[test]
    fn candidates_start_at_the_players_value_and_skip_what_is_not_offered() {
        let graphics = Graphics::parse("entityCulling:async\nlowLatency:boost\n");
        let all = candidates(&graphics, |key, _| key != "gpuCulling");
        let find = |key: &str| all.iter().find(|c| c.key == key);
        assert_eq!(find("entityCulling").unwrap().now, "async");
        assert_eq!(find("entityCulling").unwrap().others, ["off", "sync"]);
        assert!(find("lowLatency").is_none());
        assert!(find("gpuCulling").is_none());
        let lit = precise_candidates(&graphics, true);
        assert!(lit.iter().all(|c| !c.key.starts_with("greedy")));
        let greedy = || {
            precise_candidates(&graphics, false)
                .iter()
                .filter(|c| c.key.starts_with("greedy"))
                .count()
        };
        assert_eq!(greedy(), 2);
        crate::graphics::set_compact_terrain(false);
        let on_wide_terrain = greedy();
        crate::graphics::set_compact_terrain(true);
        assert_eq!(on_wide_terrain, 0);
    }

    #[test]
    fn a_status_outside_the_benchmark_world_stops_the_run() {
        assert!(in_benchmark_world(&json!({"world": WORLD})).is_ok());
        assert!(in_benchmark_world(&json!({"world": "My World"})).is_err());
        assert!(in_benchmark_world(&Value::Null).is_err());
    }

    #[test]
    fn the_flight_is_half_the_standard_path() {
        assert_eq!(
            half_path([0.0, 10.0, 0.0], [0.0, 10.0, 192.0]),
            [0.0, 10.0, 96.0]
        );
    }
}
