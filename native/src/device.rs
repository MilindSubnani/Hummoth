// what the phone or computer says about itself: less movement, bigger text, a saving battery, internet that costs money, a charger, a screen reader

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static CALM: AtomicBool = AtomicBool::new(false);
static SAVING: AtomicBool = AtomicBool::new(false);
static COSTLY: AtomicBool = AtomicBool::new(false);
static CHARGING: AtomicBool = AtomicBool::new(true);
static READING: AtomicBool = AtomicBool::new(false);
// text size in hundredths
static TEXT: AtomicU32 = AtomicU32::new(100);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    pub calm: bool,
    pub saving: bool,
    pub costly: bool,
    pub charging: bool,
    pub reading: bool,
    pub text: f32,
}

pub fn said() -> Said {
    let on = |b: &AtomicBool| b.load(Ordering::Relaxed);
    Said { calm: on(&CALM), saving: on(&SAVING), costly: on(&COSTLY), charging: on(&CHARGING), reading: on(&READING), text: TEXT.load(Ordering::Relaxed) as f32 / 100.0 }
}

// asks again, on the thread the window lives on, and says whether anything changed
pub fn ask() -> bool {
    let before = said();
    own::ask();
    said() != before
}

#[cfg(target_os = "ios")]
mod own {
    use super::*;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use std::sync::Once;

    #[link(name = "Network", kind = "framework")]
    extern "C" {
        fn nw_path_monitor_create() -> *mut AnyObject;
        fn nw_path_monitor_set_queue(monitor: *mut AnyObject, queue: *const AnyObject);
        fn nw_path_monitor_set_update_handler(monitor: *mut AnyObject, handler: *const block2::DynBlock<dyn Fn(*mut AnyObject)>);
        fn nw_path_monitor_start(monitor: *mut AnyObject);
        fn nw_path_is_expensive(path: *mut AnyObject) -> bool;
        fn nw_path_is_constrained(path: *mut AnyObject) -> bool;
        fn dispatch_get_global_queue(kind: isize, flags: usize) -> *const AnyObject;
    }

    #[link(name = "UIKit", kind = "framework")]
    extern "C" {
        fn UIAccessibilityIsReduceMotionEnabled() -> Bool;
        fn UIAccessibilityIsVoiceOverRunning() -> Bool;
    }

    // how much bigger each of the phone's own text sizes is, smallest first
    const SIZES: [(&str, u32); 12] = [
        ("AccessibilityXXXL", 145), ("AccessibilityXXL", 145), ("AccessibilityXL", 140), ("AccessibilityL", 135), ("AccessibilityM", 130), ("XXXL", 122), ("XXL", 115), ("XL", 107), ("XS", 90), ("CategoryS", 95), ("CategoryM", 100), ("CategoryL", 100),
    ];

    pub fn ask() {
        static WATCH: Once = Once::new();
        WATCH.call_once(|| unsafe {
            let monitor = nw_path_monitor_create();
            let told = block2::RcBlock::new(|path: *mut AnyObject| COSTLY.store(nw_path_is_expensive(path) || nw_path_is_constrained(path), Ordering::Relaxed));
            nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(0, 0));
            nw_path_monitor_set_update_handler(monitor, &*told);
            nw_path_monitor_start(monitor);
            let phone: Retained<AnyObject> = msg_send![class!(UIDevice), currentDevice];
            let _: () = msg_send![&*phone, setBatteryMonitoringEnabled: true];
        });
        unsafe {
            CALM.store(UIAccessibilityIsReduceMotionEnabled().as_bool(), Ordering::Relaxed);
            READING.store(UIAccessibilityIsVoiceOverRunning().as_bool(), Ordering::Relaxed);
            let info: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
            let saving: bool = msg_send![&*info, isLowPowerModeEnabled];
            SAVING.store(saving, Ordering::Relaxed);
            let phone: Retained<AnyObject> = msg_send![class!(UIDevice), currentDevice];
            let battery: isize = msg_send![&*phone, batteryState];
            // 2 is charging and 3 is full, and only a simulator doesn't know
            CHARGING.store(battery != 1, Ordering::Relaxed);
            let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
            let size: Option<Retained<NSString>> = msg_send![&*app, preferredContentSizeCategory];
            let name = size.map(|s| s.to_string()).unwrap_or_default();
            let bigger = SIZES.iter().find(|(end, _)| name.ends_with(end)).map_or(100, |s| s.1);
            TEXT.store(bigger, Ordering::Relaxed);
        }
    }
}

#[cfg(windows)]
mod own {
    use super::*;
    use std::sync::Once;
    use std::time::Duration;

    #[repr(C)]
    #[derive(Default)]
    struct Power {
        plugged: u8,
        battery: u8,
        percent: u8,
        saving: u8,
        left: u32,
        full: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemPowerStatus(power: *mut Power) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(what: u32, value: u32, out: *mut core::ffi::c_void, flags: u32) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(root: isize, key: *const u16, name: *const u16, flags: u32, kind: *mut u32, out: *mut core::ffi::c_void, size: *mut u32) -> i32;
    }

    const ANIMATIONS: u32 = 0x1042;
    const SCREEN_READER: u32 = 0x0046;
    const CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    const A_NUMBER: u32 = 0x10;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub fn ask() {
        static WATCH: Once = Once::new();
        // windows takes a moment to say what the internet costs, so it's asked away from the window
        WATCH.call_once(|| {
            std::thread::spawn(|| loop {
                COSTLY.store(costly().unwrap_or(false), Ordering::Relaxed);
                std::thread::sleep(Duration::from_secs(30));
            });
        });
        unsafe {
            let mut on = 1i32;
            if SystemParametersInfoW(ANIMATIONS, 0, (&raw mut on).cast(), 0) != 0 {
                CALM.store(on == 0, Ordering::Relaxed);
            }
            let mut reader = 0i32;
            if SystemParametersInfoW(SCREEN_READER, 0, (&raw mut reader).cast(), 0) != 0 {
                READING.store(reader != 0, Ordering::Relaxed);
            }
            let mut power = Power::default();
            if GetSystemPowerStatus(&mut power) != 0 {
                CHARGING.store(power.plugged != 0, Ordering::Relaxed);
                SAVING.store(power.saving == 1, Ordering::Relaxed);
            }
            let (mut percent, mut size) = (100u32, 4u32);
            let found = RegGetValueW(CURRENT_USER, wide("Software\\Microsoft\\Accessibility").as_ptr(), wide("TextScaleFactor").as_ptr(), A_NUMBER, std::ptr::null_mut(), (&raw mut percent).cast(), &mut size);
            TEXT.store(if found == 0 { percent.clamp(100, 145) } else { 100 }, Ordering::Relaxed);
        }
    }

    fn costly() -> windows::core::Result<bool> {
        use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
        let kind = NetworkInformation::GetInternetConnectionProfile()?.GetConnectionCost()?.NetworkCostType()?;
        Ok(kind == NetworkCostType::Fixed || kind == NetworkCostType::Variable)
    }
}

#[cfg(not(any(windows, target_os = "ios")))]
mod own {
    // the other systems have no build of their own, so a test or a picture says it for them, like HUMMOTH_DEVICE=calm,reading,text=130
    pub fn ask() {
        use super::*;
        let Ok(said) = std::env::var("HUMMOTH_DEVICE") else { return };
        for word in said.split(',') {
            match word {
                "calm" => CALM.store(true, Ordering::Relaxed),
                "saving" => SAVING.store(true, Ordering::Relaxed),
                "costly" => COSTLY.store(true, Ordering::Relaxed),
                "battery" => CHARGING.store(false, Ordering::Relaxed),
                "reading" => READING.store(true, Ordering::Relaxed),
                _ => if let Some(n) = word.strip_prefix("text=").and_then(|n| n.parse().ok()) { TEXT.store(n, Ordering::Relaxed) },
            }
        }
    }
}
