use std::ffi::CStr;
use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use ash::prelude::VkResult;
use ash::{khr, nv, vk};
use wgpu::hal::api::Vulkan;

use crate::Timings;
use crate::anti_lag::{self, AntiLag};

const SLEEP_LIMIT: Duration = Duration::from_millis(50);
const MISSED_WAITS: u32 = 3;
const SCREEN_SLICE: Duration = Duration::from_millis(20);
const SCREEN_LIMIT: Duration = Duration::from_secs(1);
const SCREEN_QUEUE: usize = 64;
const TIMED_FRAMES: usize = 64;

static LIVE: RwLock<Option<Live>> = RwLock::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn next() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

fn read() -> RwLockReadGuard<'static, Option<Live>> {
    LIVE.read().unwrap_or_else(PoisonError::into_inner)
}

#[repr(C)]
struct Numbered {
    info: vk::PresentIdKHR<'static>,
    id: u64,
}

type Mode = Option<(bool, u32)>;

#[derive(Default)]
struct Pace {
    value: u64,
    mode: Mode,
    frame: Option<u64>,
    marked: u32,
    missed: u32,
    failed: bool,
}

impl Pace {
    fn first(&mut self, marker: vk::LatencyMarkerNV) -> bool {
        let bit = 1 << marker.as_raw();
        let first = self.marked & bit == 0;
        self.marked |= bit;
        first
    }

    fn waited(&mut self, wait: VkResult<()>) -> VkResult<()> {
        match wait {
            Ok(()) => self.missed = 0,
            Err(vk::Result::TIMEOUT) if self.missed < MISSED_WAITS => self.missed += 1,
            Err(error) => return Err(error),
        }
        Ok(())
    }

    fn fail(&mut self) {
        self.failed = true;
        self.frame = None;
    }
}

fn interval_us(limit: u32) -> u32 {
    1_000_000_u32.checked_div(limit).unwrap_or(0)
}

fn sleep_limit(limit: u32) -> Duration {
    SLEEP_LIMIT + 2 * Duration::from_micros(u64::from(interval_us(limit)))
}



enum Driver {
    Nvidia {
        functions: nv::low_latency2::Device,
        semaphore: vk::Semaphore,
    },
    Amd(AntiLag),
}

struct Pacer {
    driver: Driver,
    pace: Mutex<Pace>,
}

struct Live {
    raw: ash::Device,
    swapchain: vk::SwapchainKHR,
    generation: u64,
    numbers: bool,
    numbered: AtomicPtr<Numbered>,
    screen: Option<khr::present_wait::Device>,
    pacer: Option<Pacer>,
    device: wgpu::Device,
}

impl Pacer {
    fn nvidia(instance: &ash::Instance, raw: &ash::Device) -> Option<Self> {
        let mut timeline =
            vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut timeline);
        let semaphore = unsafe { raw.create_semaphore(&info, None) }.ok()?;
        Some(Self {
            driver: Driver::Nvidia {
                functions: nv::low_latency2::Device::new(instance, raw),
                semaphore,
            },
            pace: Mutex::default(),
        })
    }

    fn amd(instance: &ash::Instance, raw: &ash::Device) -> Option<Self> {
        Some(Self {
            driver: Driver::Amd(AntiLag::new(instance, raw)?),
            pace: Mutex::default(),
        })
    }

    fn pace(&self) -> MutexGuard<'_, Pace> {
        self.pace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_mode(&self, swapchain: vk::SwapchainKHR, mode: Mode) -> VkResult<()> {
        match &self.driver {
            Driver::Nvidia { functions, .. } => {
                let info = vk::LatencySleepModeInfoNV::default()
                    .low_latency_mode(mode.is_some())
                    .low_latency_boost(mode.is_some_and(|(boost, _)| boost))
                    .minimum_interval_us(mode.map_or(0, |(_, limit)| interval_us(limit)));
                unsafe { functions.set_latency_sleep_mode(swapchain, Some(&info)) }
            }
            Driver::Amd(anti_lag) => {
                if mode.is_none() {
                    anti_lag.release();
                }
                Ok(())
            }
        }
    }

    fn sleep(
        &self,
        raw: &ash::Device,
        swapchain: vk::SwapchainKHR,
        pace: &mut Pace,
        frame: u64,
        limit: u32,
    ) -> VkResult<()> {
        let longest = sleep_limit(limit) * (1 << pace.missed);
        match &self.driver {
            Driver::Nvidia {
                functions,
                semaphore,
            } => {
                pace.value += 1;
                let (semaphores, values) = ([*semaphore], [pace.value]);
                let info = vk::LatencySleepInfoNV::default()
                    .signal_semaphore(*semaphore)
                    .value(pace.value);
                let wait = vk::SemaphoreWaitInfo::default()
                    .semaphores(&semaphores)
                    .values(&values);
                unsafe {
                    functions
                        .latency_sleep(swapchain, &info)
                        .and_then(|()| raw.wait_semaphores(&wait, nanos(longest)))
                }
            }
            Driver::Amd(anti_lag) => {
                let began = Instant::now();
                anti_lag.before_input(frame, limit);
                if began.elapsed() > longest {
                    Err(vk::Result::TIMEOUT)
                } else {
                    Ok(())
                }
            }
        }
    }

    fn mark(&self, swapchain: vk::SwapchainKHR, pace: &mut Pace, markers: &[vk::LatencyMarkerNV]) {
        let Some(frame) = pace.frame else {
            return;
        };
        let Driver::Nvidia { functions, .. } = &self.driver else {
            return;
        };
        for marker in markers {
            if pace.first(*marker) {
                let info = vk::SetLatencyMarkerInfoNV::default()
                    .present_id(frame)
                    .marker(*marker);
                unsafe { functions.set_latency_marker(swapchain, &info) };
            }
        }
    }
}

impl Live {
    fn new(device: &wgpu::Device, surface: &wgpu::Surface<'_>, enabled: Enabled) -> Option<Self> {
        let swapchain = {
            let surface = unsafe { surface.as_hal::<Vulkan>() }?;
            surface.raw_native_swapchain()?
        };
        let hal = unsafe { device.as_hal::<Vulkan>() }?;
        let (instance, raw) = (hal.shared_instance().raw_instance(), hal.raw_device());
        Some(Self {
            raw: raw.clone(),
            swapchain,
            generation: next(),
            numbers: enabled.numbers,
            numbered: AtomicPtr::new(ptr::null_mut()),
            screen: hal
                .enabled_device_extensions()
                .contains(&khr::present_wait::NAME)
                .then(|| khr::present_wait::Device::new(instance, raw)),
            pacer: if enabled.nvidia {
                Pacer::nvidia(instance, raw)
            } else if enabled.amd {
                Pacer::amd(instance, raw)
            } else {
                None
            },
            device: device.clone(),
        })
    }

    fn number(&self, surface: &wgpu::Surface<'_>, id: u64) -> bool {
        if !self.numbers {
            return false;
        }
        let Some(surface) = (unsafe { surface.as_hal::<Vulkan>() }) else {
            return false;
        };
        if surface.raw_native_swapchain() != Some(self.swapchain) {
            return false;
        }
        let mut numbered = self.numbered.load(Ordering::Acquire);
        if numbered.is_null() {
            numbered = Box::into_raw(Box::new(Numbered {
                info: vk::PresentIdKHR::default(),
                id,
            }));
            self.numbered.store(numbered, Ordering::Release);
        }
        unsafe {
            (*numbered).id = id;
            (*numbered).info = vk::PresentIdKHR::default();
            (*numbered).info.swapchain_count = 1;
            (*numbered).info.p_present_ids = &raw const (*numbered).id;
            surface.set_next_present_chain(numbered.cast());
        }
        true
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let numbered = *self.numbered.get_mut();
        if !numbered.is_null() {
            drop(unsafe { Box::from_raw(numbered) });
        }
        if let Some(pacer) = &self.pacer
            && let Driver::Nvidia { semaphore, .. } = &pacer.driver
            && let pace = pacer.pace()
            && !pace.failed
            && pace.missed == 0
        {
            unsafe { self.raw.destroy_semaphore(*semaphore, None) };
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Features {
    pub(crate) present_id: bool,
    pub(crate) present_wait: bool,
    timeline: bool,
}

pub(crate) fn features(adapter: &wgpu::hal::vulkan::Adapter) -> Features {
    let shared = adapter.shared_instance();
    let (instance, device) = (shared.raw_instance(), adapter.raw_physical_device());
    let version = unsafe { instance.get_physical_device_properties(device) }.api_version;
    if shared.instance_api_version().min(version) < vk::API_VERSION_1_2 {
        return Features::default();
    }
    let mut present_id = vk::PhysicalDevicePresentIdFeaturesKHR::default();
    let mut present_wait = vk::PhysicalDevicePresentWaitFeaturesKHR::default();
    let mut timeline = vk::PhysicalDeviceTimelineSemaphoreFeatures::default();
    let mut all = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut present_id)
        .push_next(&mut present_wait)
        .push_next(&mut timeline);
    unsafe { instance.get_physical_device_features2(device, &mut all) };
    Features {
        present_id: present_id.present_id == vk::TRUE,
        present_wait: present_wait.present_wait == vk::TRUE,
        timeline: timeline.timeline_semaphore == vk::TRUE,
    }
}

pub fn device_extensions(adapter: &wgpu::Adapter, screen: bool, paced: bool) -> Vec<String> {
    let mut names = Vec::new();
    if !screen && !paced {
        return names;
    }
    let Some(hal) = (unsafe { adapter.as_hal::<Vulkan>() }) else {
        return names;
    };
    let instance = hal.shared_instance().raw_instance();
    let Ok(offered) =
        (unsafe { instance.enumerate_device_extension_properties(hal.raw_physical_device()) })
    else {
        return names;
    };
    let offers = |name: &'static CStr| {
        offered
            .iter()
            .any(|e| e.extension_name_as_c_str() == Ok(name))
    };
    let features = features(&hal);
    let numbers = features.present_id && offers(khr::present_id::NAME);
    let screen =
        screen && numbers && features.present_wait && offers(khr::present_wait::NAME);
    let nvidia = paced && numbers && features.timeline && offers(nv::low_latency2::NAME);
    let amd = paced
        && !nvidia
        && offers(anti_lag::NAME)
        && anti_lag::supported(instance, hal.raw_physical_device());
    for (wanted, name) in [
        (screen || nvidia, khr::present_id::NAME),
        (screen, khr::present_wait::NAME),
        (nvidia, nv::low_latency2::NAME),
        (amd, anti_lag::NAME),
    ] {
        if wanted {
            names.push(name.to_string_lossy().into_owned());
        }
    }
    names
}

#[derive(Clone, Copy, Default)]
struct Enabled {
    numbers: bool,
    nvidia: bool,
    amd: bool,
}

pub fn forget(device: &wgpu::Device) {
    let mut live = LIVE.write().unwrap_or_else(PoisonError::into_inner);
    if live.as_ref().is_some_and(|live| live.device == *device) {
        *live = None;
    }
}

pub fn configure(
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
    config: &wgpu::SurfaceConfiguration,
) {
    let mut live = LIVE.write().unwrap_or_else(PoisonError::into_inner);
    *live = None;
    let enabled = unsafe { device.as_hal::<Vulkan>() }.map_or(Enabled::default(), |hal| {
        let names = hal.enabled_device_extensions();
        Enabled {
            numbers: names.contains(&khr::present_id::NAME),
            nvidia: names.contains(&nv::low_latency2::NAME),
            amd: names.contains(&anti_lag::NAME),
        }
    });
    if enabled.nvidia {
        allow_pacing(surface);
    }
    surface.configure(device, config);
    if enabled.numbers || enabled.amd {
        *live = Live::new(device, surface, enabled);
    }
}

fn allow_pacing(surface: &wgpu::Surface<'_>) {
    let Some(hal) = (unsafe { surface.as_hal::<Vulkan>() }) else {
        return;
    };
    if unsafe { hal.raw_native_handle() }.is_none() {
        return;
    }
    let info = Box::into_raw(Box::new(
        vk::SwapchainLatencyCreateInfoNV::default().latency_mode_enable(true),
    ));
    unsafe { hal.set_next_swapchain_create_chain(info.cast()) };
}

pub fn sleep(device: &wgpu::Device, boost: Option<bool>, limit: u32) -> bool {
    let live = read();
    let Some(live) = live.as_ref().filter(|live| live.device == *device) else {
        return false;
    };
    let Some(pacer) = &live.pacer else {
        return false;
    };
    let mut pace = pacer.pace();
    if pace.failed {
        return false;
    }
    let mode = boost.map(|boost| (boost, limit));
    if pace.mode != mode {
        if let Err(error) = pacer.set_mode(live.swapchain, mode) {
            log::warn!("Horizon renderer: the low latency mode was refused ({error})");
            pace.fail();
            return false;
        }
        pace.mode = mode;
    }
    if mode.is_none() {
        pace.frame = None;
        return false;
    }
    if pace.frame.is_some() {
        return true;
    }
    let frame = next();
    let wait = pacer.sleep(&live.raw, live.swapchain, &mut pace, frame, limit);
    if let Err(error) = pace.waited(wait) {
        log::warn!("Horizon renderer: the low latency wait failed ({error}); it is off");
        pace.fail();
        let _ = pacer.set_mode(live.swapchain, None);
        return false;
    }
    pace.frame = Some(frame);
    pace.marked = 0;
    pacer.mark(
        live.swapchain,
        &mut pace,
        &[vk::LatencyMarkerNV::SIMULATION_START],
    );
    true
}

fn mark(device: &wgpu::Device, markers: &[vk::LatencyMarkerNV], presented: bool) {
    let live = read();
    let Some(live) = live.as_ref().filter(|live| live.device == *device) else {
        return;
    };
    let Some(pacer) = &live.pacer else {
        return;
    };
    let mut pace = pacer.pace();
    pacer.mark(live.swapchain, &mut pace, markers);
    if presented {
        pace.frame = None;
    }
}

pub fn sampled(device: &wgpu::Device) {
    mark(device, &[vk::LatencyMarkerNV::INPUT_SAMPLE], false);
}

pub fn simulated(device: &wgpu::Device) {
    mark(
        device,
        &[
            vk::LatencyMarkerNV::INPUT_SAMPLE,
            vk::LatencyMarkerNV::SIMULATION_END,
        ],
        false,
    );
}

pub fn drawing(device: &wgpu::Device) {
    mark(device, &[vk::LatencyMarkerNV::RENDERSUBMIT_START], false);
}

pub fn presented(device: &wgpu::Device) {
    mark(device, &[vk::LatencyMarkerNV::PRESENT_END], true);
}



pub fn timings(device: &wgpu::Device) -> Option<Timings> {
    let live = read();
    let live = live.as_ref().filter(|live| live.device == *device)?;
    let pacer = live.pacer.as_ref()?;
    let Driver::Nvidia { functions, .. } = &pacer.driver else {
        return None;
    };
    let pace = pacer.pace();
    if pace.failed || pace.mode.is_none() {
        return None;
    }
    let mut reports = vec![vk::LatencyTimingsFrameReportNV::default(); TIMED_FRAMES];
    let count = {
        let mut info = vk::GetLatencyMarkerInfoNV::default().timings(&mut reports);
        unsafe { functions.get_latency_timings(live.swapchain, &mut info) };
        info.timing_count as usize
    };
    average(&reports[..count.min(TIMED_FRAMES)])
}

fn average(reports: &[vk::LatencyTimingsFrameReportNV<'_>]) -> Option<Timings> {
    let whole = |report: &&vk::LatencyTimingsFrameReportNV<'_>| {
        report.input_sample_time_us != 0
            && report.gpu_render_end_time_us > report.input_sample_time_us
    };
    let count = reports.iter().filter(whole).count();
    if count == 0 {
        return None;
    }
    let mean = |span: fn(&vk::LatencyTimingsFrameReportNV<'_>) -> (u64, u64)| {
        let total: u64 = reports
            .iter()
            .filter(whole)
            .map(span)
            .map(|(from, to)| to.saturating_sub(from))
            .sum();
        total as f32 / count as f32 / 1000.0
    };
    Some(Timings {
        total: mean(|r| (r.input_sample_time_us, r.gpu_render_end_time_us)),
        simulation: mean(|r| (r.sim_start_time_us, r.sim_end_time_us)),
        submit: mean(|r| (r.render_submit_start_time_us, r.render_submit_end_time_us)),
        driver: mean(|r| (r.driver_start_time_us, r.driver_end_time_us)),
        queue: mean(|r| (r.os_render_queue_start_time_us, r.os_render_queue_end_time_us)),
        gpu: mean(|r| (r.gpu_render_start_time_us, r.gpu_render_end_time_us)),
    })
}



pub fn presenting(
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
    input: Option<(Instant, fn(Instant))>,
) {
    let live = read();
    let Some(live) = live.as_ref().filter(|live| live.device == *device) else {
        return;
    };
    let mut pace = live.pacer.as_ref().map(|pacer| (pacer, pacer.pace()));
    let frame = pace.as_ref().and_then(|(_, pace)| pace.frame);
    let input = input.filter(|_| live.screen.is_some());
    if frame.is_none() && input.is_none() {
        return;
    }
    let id = frame.unwrap_or_else(next);
    if live.number(surface, id)
        && let Some((input, report)) = input
        && let Some(watcher) = watcher()
    {
        let _ = watcher.try_send(Shown {
            generation: live.generation,
            id,
            input,
            report,
        });
    }
    if let (Some((pacer, pace)), Some(frame)) = (&mut pace, frame) {
        pacer.mark(
            live.swapchain,
            pace,
            &[
                vk::LatencyMarkerNV::RENDERSUBMIT_END,
                vk::LatencyMarkerNV::PRESENT_START,
            ],
        );
        if let Driver::Amd(anti_lag) = &pacer.driver {
            anti_lag.before_present(frame, pace.mode.map_or(0, |(_, limit)| limit));
        }
    }
}

struct Shown {
    generation: u64,
    id: u64,
    input: Instant,
    report: fn(Instant),
}

impl Shown {
    fn watch(&self) {
        while self.input.elapsed() < SCREEN_LIMIT {
            let live = read();
            let Some(live) = live
                .as_ref()
                .filter(|live| live.generation == self.generation)
            else {
                return;
            };
            let Some(screen) = &live.screen else {
                return;
            };
            let shown =
                unsafe { screen.wait_for_present(live.swapchain, self.id, nanos(SCREEN_SLICE)) };
            match shown {
                Ok(()) | Err(vk::Result::SUBOPTIMAL_KHR) => return (self.report)(self.input),
                Err(vk::Result::TIMEOUT) => {}
                Err(_) => return,
            }
        }
    }
}

fn watcher() -> Option<&'static SyncSender<Shown>> {
    static WATCHER: OnceLock<Option<SyncSender<Shown>>> = OnceLock::new();
    WATCHER
        .get_or_init(|| {
            let (sender, frames) = sync_channel::<Shown>(SCREEN_QUEUE);
            std::thread::Builder::new()
                .name("Screen latency".into())
                .spawn(move || frames.iter().for_each(|frame| frame.watch()))
                .ok()
                .map(|_| sender)
        })
        .as_ref()
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_goes_out_once_a_frame() {
        let mut pace = Pace::default();
        assert!(pace.first(vk::LatencyMarkerNV::INPUT_SAMPLE));
        assert!(!pace.first(vk::LatencyMarkerNV::INPUT_SAMPLE));
        assert!(pace.first(vk::LatencyMarkerNV::SIMULATION_START));
    }

    #[test]
    fn a_late_frame_does_not_end_the_pacing() {
        let mut pace = Pace::default();
        let late = Err(vk::Result::TIMEOUT);
        for _ in 0..3 {
            for _ in 0..MISSED_WAITS {
                assert_eq!(pace.waited(late), Ok(()));
            }
            assert_eq!(pace.waited(Ok(())), Ok(()));
        }
        for _ in 0..MISSED_WAITS {
            assert_eq!(pace.waited(late), Ok(()));
        }
        assert_eq!(pace.waited(late), late);
        let lost = Err(vk::Result::ERROR_DEVICE_LOST);
        assert_eq!(Pace::default().waited(lost), lost);
    }

    #[test]
    fn the_wait_is_longer_than_the_frame_limit_asks() {
        assert_eq!(interval_us(0), 0);
        assert_eq!(interval_us(100), 10_000);
        assert_eq!(sleep_limit(0), SLEEP_LIMIT);
        assert!(sleep_limit(10) > Duration::from_millis(100));
    }

    #[test]
    fn unfinished_frames_do_not_count_in_the_driver_timings() {
        let whole = vk::LatencyTimingsFrameReportNV {
            input_sample_time_us: 1000,
            gpu_render_start_time_us: 4000,
            gpu_render_end_time_us: 6000,
            ..Default::default()
        };
        let open = vk::LatencyTimingsFrameReportNV {
            gpu_render_end_time_us: 0,
            ..whole
        };
        assert!(average(&[open]).is_none());
        let timings = average(&[whole, open]).unwrap();
        assert_eq!((timings.total, timings.gpu), (5.0, 2.0));
    }
}
