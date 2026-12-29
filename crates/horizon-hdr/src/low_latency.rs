use std::ffi::CStr;
use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use ash::{khr, nv, vk};
use wgpu::hal::api::Vulkan;

const SLEEP_LIMIT: Duration = Duration::from_millis(50);
const SCREEN_SLICE: Duration = Duration::from_millis(20);
const SCREEN_LIMIT: Duration = Duration::from_secs(1);
const SCREEN_QUEUE: usize = 64;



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

#[derive(Default)]
struct Pace {
    value: u64,
    boost: Option<bool>,
    frame: Option<u64>,
    failed: bool,
}

struct Reflex {
    functions: nv::low_latency2::Device,
    semaphore: vk::Semaphore,
    pace: Mutex<Pace>,
}

struct Live {
    raw: ash::Device,
    swapchain: vk::SwapchainKHR,
    generation: u64,
    numbered: AtomicPtr<Numbered>,
    screen: Option<khr::present_wait::Device>,
    reflex: Option<Reflex>,
    device: wgpu::Device,
}



impl Reflex {
    fn new(instance: &ash::Instance, raw: &ash::Device) -> Option<Self> {
        let mut timeline =
            vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut timeline);
        let semaphore = unsafe { raw.create_semaphore(&info, None) }.ok()?;
        Some(Self {
            functions: nv::low_latency2::Device::new(instance, raw),
            semaphore,
            pace: Mutex::default(),
        })
    }

    fn pace(&self) -> MutexGuard<'_, Pace> {
        self.pace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_mode(
        &self,
        swapchain: vk::SwapchainKHR,
        boost: Option<bool>,
    ) -> ash::prelude::VkResult<()> {
        let mode = vk::LatencySleepModeInfoNV::default()
            .low_latency_mode(boost.is_some())
            .low_latency_boost(boost == Some(true));
        unsafe {
            self.functions
                .set_latency_sleep_mode(swapchain, Some(&mode))
        }
    }

    fn mark(&self, swapchain: vk::SwapchainKHR, frame: u64, markers: &[vk::LatencyMarkerNV]) {
        for marker in markers {
            let info = vk::SetLatencyMarkerInfoNV::default()
                .present_id(frame)
                .marker(*marker);
            unsafe { self.functions.set_latency_marker(swapchain, &info) };
        }
    }
}

impl Live {
    fn new(device: &wgpu::Device, surface: &wgpu::Surface<'_>, paced: bool) -> Option<Self> {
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
            numbered: AtomicPtr::new(ptr::null_mut()),
            screen: hal
                .enabled_device_extensions()
                .contains(&khr::present_wait::NAME)
                .then(|| khr::present_wait::Device::new(instance, raw)),
            reflex: paced.then(|| Reflex::new(instance, raw)).flatten(),
            device: device.clone(),
        })
    }

    fn keep(&self, numbered: *mut Numbered) {
        let old = self.numbered.swap(numbered, Ordering::AcqRel);
        if !old.is_null() {
            drop(unsafe { Box::from_raw(old) });
        }
    }

    fn number(&self, surface: &wgpu::Surface<'_>, id: u64) -> bool {
        let Some(surface) = (unsafe { surface.as_hal::<Vulkan>() }) else {
            return false;
        };
        if surface.raw_native_swapchain() != Some(self.swapchain) {
            return false;
        }
        let numbered = Box::into_raw(Box::new(Numbered {
            info: vk::PresentIdKHR::default(),
            id,
        }));
        unsafe {
            (*numbered).info.swapchain_count = 1;
            (*numbered).info.p_present_ids = &raw const (*numbered).id;
            surface.set_next_present_chain(numbered.cast());
        }
        self.keep(numbered);
        true
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.keep(ptr::null_mut());
        if let Some(reflex) = &self.reflex
            && !reflex.pace().failed
        {
            unsafe { self.raw.destroy_semaphore(reflex.semaphore, None) };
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
    if !features.present_id || !offers(khr::present_id::NAME) {
        return names;
    }
    let screen = screen && features.present_wait && offers(khr::present_wait::NAME);
    let paced = paced && features.timeline && offers(nv::low_latency2::NAME);
    for (wanted, name) in [
        (screen || paced, khr::present_id::NAME),
        (screen, khr::present_wait::NAME),
        (paced, nv::low_latency2::NAME),
    ] {
        if wanted {
            names.push(name.to_string_lossy().into_owned());
        }
    }
    names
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
    let (numbers, paced) = unsafe { device.as_hal::<Vulkan>() }.map_or((false, false), |hal| {
        let enabled = hal.enabled_device_extensions();
        (
            enabled.contains(&khr::present_id::NAME),
            enabled.contains(&nv::low_latency2::NAME),
        )
    });
    if paced {
        allow_pacing(surface);
    }
    surface.configure(device, config);
    if numbers {
        *live = Live::new(device, surface, paced);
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



pub fn sleep(device: &wgpu::Device, boost: Option<bool>) -> bool {
    let live = read();
    let Some(live) = live.as_ref().filter(|live| live.device == *device) else {
        return false;
    };
    let Some(reflex) = &live.reflex else {
        return false;
    };
    let mut pace = reflex.pace();
    if pace.failed {
        return false;
    }
    if pace.boost != boost {
        if let Err(error) = reflex.set_mode(live.swapchain, boost) {
            log::warn!("Horizon renderer: the low latency mode was refused ({error})");
            pace.failed = true;
            pace.frame = None;
            return false;
        }
        pace.boost = boost;
    }
    if boost.is_none() {
        pace.frame = None;
        return false;
    }
    if pace.frame.is_some() {
        return true;
    }
    pace.value += 1;
    let (semaphores, values) = ([reflex.semaphore], [pace.value]);
    let info = vk::LatencySleepInfoNV::default()
        .signal_semaphore(reflex.semaphore)
        .value(pace.value);
    let wait = vk::SemaphoreWaitInfo::default()
        .semaphores(&semaphores)
        .values(&values);
    let slept = unsafe {
        reflex
            .functions
            .latency_sleep(live.swapchain, &info)
            .and_then(|()| live.raw.wait_semaphores(&wait, nanos(SLEEP_LIMIT)))
    };
    if let Err(error) = slept {
        log::warn!("Horizon renderer: the low latency wait failed ({error}); it is off");
        pace.failed = true;
        let _ = reflex.set_mode(live.swapchain, None);
        return false;
    }
    let frame = next();
    pace.frame = Some(frame);
    reflex.mark(
        live.swapchain,
        frame,
        &[
            vk::LatencyMarkerNV::SIMULATION_START,
            vk::LatencyMarkerNV::INPUT_SAMPLE,
        ],
    );
    true
}

fn mark(device: &wgpu::Device, markers: &[vk::LatencyMarkerNV], presented: bool) {
    let live = read();
    let Some(live) = live.as_ref().filter(|live| live.device == *device) else {
        return;
    };
    let Some(reflex) = &live.reflex else {
        return;
    };
    let mut pace = reflex.pace();
    if let Some(frame) = pace.frame {
        reflex.mark(live.swapchain, frame, markers);
    }
    if presented {
        pace.frame = None;
    }
}

pub fn drawing(device: &wgpu::Device) {
    mark(
        device,
        &[
            vk::LatencyMarkerNV::SIMULATION_END,
            vk::LatencyMarkerNV::RENDERSUBMIT_START,
        ],
        false,
    );
}

pub fn presented(device: &wgpu::Device) {
    mark(device, &[vk::LatencyMarkerNV::PRESENT_END], true);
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
    let frame = live.reflex.as_ref().and_then(|reflex| reflex.pace().frame);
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
    if let (Some(reflex), Some(frame)) = (&live.reflex, frame) {
        reflex.mark(
            live.swapchain,
            frame,
            &[
                vk::LatencyMarkerNV::RENDERSUBMIT_END,
                vk::LatencyMarkerNV::PRESENT_START,
            ],
        );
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
