use std::ffi::{CStr, c_void};
use std::ptr;

use ash::vk;

pub(crate) const NAME: &CStr = c"VK_AMD_anti_lag";

const MODE_DRIVER: i32 = 0;
const MODE_ON: i32 = 1;
const STAGE_INPUT: i32 = 0;
const STAGE_PRESENT: i32 = 1;

type Update = unsafe extern "system" fn(vk::Device, *const Data);

#[repr(C)]
pub(crate) struct Features {
    s_type: vk::StructureType,
    p_next: *mut c_void,
    anti_lag: vk::Bool32,
}

unsafe impl vk::ExtendsPhysicalDeviceFeatures2 for Features {}
unsafe impl vk::ExtendsDeviceCreateInfo for Features {}

impl Features {
    pub(crate) fn new(anti_lag: bool) -> Self {
        Self {
            s_type: vk::StructureType::from_raw(1_000_476_000),
            p_next: ptr::null_mut(),
            anti_lag: vk::Bool32::from(anti_lag),
        }
    }
}

#[repr(C)]
struct Data {
    s_type: vk::StructureType,
    p_next: *const c_void,
    mode: i32,
    max_fps: u32,
    presentation: *const Presentation,
}

#[repr(C)]
struct Presentation {
    s_type: vk::StructureType,
    p_next: *mut c_void,
    stage: i32,
    frame: u64,
}



pub(crate) fn supported(instance: &ash::Instance, device: vk::PhysicalDevice) -> bool {
    let mut anti_lag = Features::new(false);
    let mut all = vk::PhysicalDeviceFeatures2::default().push_next(&mut anti_lag);
    unsafe { instance.get_physical_device_features2(device, &mut all) };
    anti_lag.anti_lag == vk::TRUE
}



pub(crate) struct AntiLag {
    update: Update,
    device: vk::Device,
}

impl AntiLag {
    pub(crate) fn new(instance: &ash::Instance, device: &ash::Device) -> Option<Self> {
        let device = device.handle();
        let update =
            unsafe { instance.get_device_proc_addr(device, c"vkAntiLagUpdateAMD".as_ptr()) }?;
        Some(Self {
            update: unsafe { std::mem::transmute::<unsafe extern "system" fn(), Update>(update) },
            device,
        })
    }

    pub(crate) fn before_input(&self, frame: u64, max_fps: u32) {
        self.send(MODE_ON, max_fps, Some((STAGE_INPUT, frame)));
    }

    pub(crate) fn before_present(&self, frame: u64, max_fps: u32) {
        self.send(MODE_ON, max_fps, Some((STAGE_PRESENT, frame)));
    }

    pub(crate) fn release(&self) {
        self.send(MODE_DRIVER, 0, None);
    }

    fn send(&self, mode: i32, max_fps: u32, stage: Option<(i32, u64)>) {
        let presentation = stage.map(|(stage, frame)| Presentation {
            s_type: vk::StructureType::from_raw(1_000_476_002),
            p_next: ptr::null_mut(),
            stage,
            frame,
        });
        let data = Data {
            s_type: vk::StructureType::from_raw(1_000_476_001),
            p_next: ptr::null(),
            mode,
            max_fps,
            presentation: presentation.as_ref().map_or(ptr::null(), ptr::from_ref),
        };
        unsafe { (self.update)(self.device, &raw const data) };
    }
}
