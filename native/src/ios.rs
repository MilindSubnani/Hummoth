// the parts of the iphone app that only the system can do: the audio session, the files app's picker, and opening links

use crate::backend::Wake;
use block2::{DynBlock, RcBlock};
use dispatch2::DispatchQueue;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{class, define_class, msg_send, sel, AnyThread, DefinedClass, Encode, Encoding};
use objc2_avf_audio::{
    AVAudioSession, AVAudioSessionCategoryOptions, AVAudioSessionCategoryPlayAndRecord, AVAudioSessionCategoryPlayback, AVAudioSessionInterruptionNotification, AVAudioSessionInterruptionOptionKey, AVAudioSessionInterruptionOptions,
    AVAudioSessionInterruptionType, AVAudioSessionInterruptionTypeKey, AVAudioSessionRouteChangeNotification, AVAudioSessionRouteChangeReason, AVAudioSessionRouteChangeReasonKey,
};
use objc2_foundation::{NSArray, NSDictionary, NSNotification, NSNotificationCenter, NSNumber, NSString, NSURL};
use souvlaki::MediaControlEvent;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

// the types a picker takes live here, which nothing else links
#[link(name = "UniformTypeIdentifiers", kind = "framework")]
extern "C" {}

// every app keeps to its own folder, so the library goes in its application support, and songs need the playback audio session
pub fn prepare() {
    if let Some(home) = std::env::var_os("HOME") {
        let support = PathBuf::from(home).join("Library").join("Application Support");
        let _ = std::fs::create_dir_all(&support);
        std::env::set_var("MOCHY_DATA_DIR", support);
    }
    mochy_core::integrations::set_opener(open_link);
    // playback keeps songs going with the screen locked and through the silent switch, like any music app
    let session = unsafe { AVAudioSession::sharedInstance() };
    if let Some(category) = unsafe { AVAudioSessionCategoryPlayback } {
        let _ = unsafe { session.setCategory_error(category) };
    }
    activate();
}

// the small knock under a finger, which only the thread the app draws on may ask for
pub fn knock() {
    unsafe {
        let made: Allocated<AnyObject> = msg_send![class!(UIImpactFeedbackGenerator), alloc];
        // 0 is the light one
        let made: Retained<AnyObject> = msg_send![made, initWithStyle: 0isize];
        let _: () = msg_send![&*made, impactOccurred];
    }
}

// an iphone only lets an app hear once it says it records as well as plays, and plays better when it says that no longer
pub fn hearing(on: bool) {
    let wanted = if on { unsafe { AVAudioSessionCategoryPlayAndRecord } } else { unsafe { AVAudioSessionCategoryPlayback } };
    if let Some(category) = wanted {
        let _ = unsafe { AVAudioSession::sharedInstance().setCategory_error(category) };
    }
    activate();
}

// the same while music plays on, kept on the speaker or the bluetooth it was on instead of moving to the earpiece
pub fn hearing_the_room(on: bool) {
    if !on {
        return hearing(false);
    }
    if let Some(category) = unsafe { AVAudioSessionCategoryPlayAndRecord } {
        let keep = AVAudioSessionCategoryOptions::DefaultToSpeaker | AVAudioSessionCategoryOptions::AllowBluetoothA2DP | AVAudioSessionCategoryOptions::AllowAirPlay;
        let _ = unsafe { AVAudioSession::sharedInstance().setCategory_withOptions_error(category, keep) };
    }
    activate();
}

// takes the speaker back, which a phone call or another app may have ended up with
fn activate() {
    let _ = unsafe { AVAudioSession::sharedInstance().setActive_error(true) };
}

static PLAYING: AtomicBool = AtomicBool::new(false);

pub fn set_playing(on: bool) {
    if !PLAYING.swap(on, Ordering::Relaxed) && on {
        activate();
    }
}

fn number(notification: &NSNotification, key: Option<&NSString>) -> Option<usize> {
    let value = notification.userInfo()?.objectForKey(key?)?;
    Some(value.downcast::<NSNumber>().ok()?.unsignedIntegerValue())
}

// pauses for a phone call and picks up after it, and pauses when headphones come out so songs never blare from the speaker
pub fn watch_audio(events: Arc<Mutex<Vec<MediaControlEvent>>>, wake: Wake) {
    let send = move |event| {
        if let Ok(mut events) = events.lock() {
            events.push(event);
        }
        wake();
    };
    let center = NSNotificationCenter::defaultCenter();
    let interrupted = {
        let send = send.clone();
        // only what the call itself cut off comes back, never a song paused before it
        let cut_off = AtomicBool::new(false);
        RcBlock::new(move |notification: NonNull<NSNotification>| {
            let notification = unsafe { notification.as_ref() };
            let Some(kind) = number(notification, unsafe { AVAudioSessionInterruptionTypeKey }) else { return };
            if AVAudioSessionInterruptionType(kind) == AVAudioSessionInterruptionType::Began {
                cut_off.store(PLAYING.load(Ordering::Relaxed), Ordering::Relaxed);
                return send(MediaControlEvent::Pause);
            }
            let options = AVAudioSessionInterruptionOptions(number(notification, unsafe { AVAudioSessionInterruptionOptionKey }).unwrap_or(0));
            if cut_off.swap(false, Ordering::Relaxed) && options.contains(AVAudioSessionInterruptionOptions::ShouldResume) {
                send(MediaControlEvent::Play);
            }
        })
    };
    let rerouted = RcBlock::new(move |notification: NonNull<NSNotification>| {
        let reason = number(unsafe { notification.as_ref() }, unsafe { AVAudioSessionRouteChangeReasonKey });
        if reason.map(AVAudioSessionRouteChangeReason) == Some(AVAudioSessionRouteChangeReason::OldDeviceUnavailable) {
            send(MediaControlEvent::Pause);
        }
    });
    // these stay for as long as the app runs, so the tokens for taking them back aren't kept
    unsafe {
        if let Some(name) = AVAudioSessionInterruptionNotification {
            std::mem::forget(center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &interrupted));
        }
        if let Some(name) = AVAudioSessionRouteChangeNotification {
            std::mem::forget(center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &rerouted));
        }
    }
}

// how often the screen may call, laid out the way core animation takes it
#[repr(C)]
#[derive(Clone, Copy)]
struct FrameRates {
    least: f32,
    most: f32,
    wanted: f32,
}

unsafe impl Encode for FrameRates {
    const ENCODING: Encoding = Encoding::Struct("CAFrameRateRange", &[Encoding::Float, Encoding::Float, Encoding::Float]);
}

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no Drop of its own
    #[unsafe(super(NSObject))]
    #[name = "HummothScreenClock"]
    #[ivars = Wake]
    struct ScreenClock;

    impl ScreenClock {
        #[unsafe(method(tick:))]
        fn tick(&self, _link: &AnyObject) {
            TICKED.store(true, Ordering::Relaxed);
            (self.ivars())();
        }
    }
);

static TICKED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static SCREEN: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

extern "C" {
    // it has to be the system's own copy, since run loops know it by where it is and not by what it says
    static NSRunLoopCommonModes: &'static NSString;
}

// has the screen itself say when each frame is due, since asking uikit to redraw paints a hidden full screen picture every time and keeps no beat
pub fn start_screen_clock(wake: Wake) {
    let clock = ScreenClock::alloc().set_ivars(wake);
    let clock: Retained<ScreenClock> = unsafe { msg_send![super(clock), init] };
    unsafe {
        let link: Retained<AnyObject> = msg_send![class!(CADisplayLink), displayLinkWithTarget: &*clock, selector: sel!(tick:)];
        let _: () = msg_send![&*link, setPreferredFrameRateRange: FrameRates { least: 60.0, most: 120.0, wanted: 120.0 }];
        let main: Retained<AnyObject> = msg_send![class!(NSRunLoop), mainRunLoop];
        let _: () = msg_send![&*link, addToRunLoop: &*main, forMode: NSRunLoopCommonModes];
        SCREEN.with(|kept| *kept.borrow_mut() = Some(link));
    }
}

// how often the screen is asked for at most, since a phone that draws half as often lasts longer
pub fn screen_rate(most: u32) {
    static NOW: AtomicU32 = AtomicU32::new(120);
    if NOW.swap(most, Ordering::Relaxed) == most {
        return;
    }
    let most = most.max(60) as f32;
    SCREEN.with(|link| {
        if let Some(link) = &*link.borrow() {
            let _: () = unsafe { msg_send![&**link, setPreferredFrameRateRange: FrameRates { least: 60.0, most, wanted: most }] };
        }
    });
}

// lets the clock rest while nothing on screen moves
pub fn run_screen_clock(on: bool) {
    SCREEN.with(|link| {
        if let Some(link) = &*link.borrow() {
            let _: () = unsafe { msg_send![&**link, setPaused: !on] };
        }
    });
}

// whether this wake came from the screen being ready for a frame
pub fn take_tick() -> bool {
    TICKED.swap(false, Ordering::Relaxed)
}

type Answer = oneshot::Sender<Vec<PathBuf>>;

pub struct Asked(RefCell<Option<Answer>>);

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one has no Drop of its own
    #[unsafe(super(NSObject))]
    #[name = "HummothPickerDelegate"]
    #[ivars = Asked]
    struct PickerDelegate;

    impl PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _picker: &AnyObject, urls: &NSArray<NSURL>) {
            self.answer(urls.iter().filter_map(|url| url.path()).map(|path| PathBuf::from(path.to_string())).collect());
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _picker: &AnyObject) {
            self.answer(Vec::new());
        }
    }
);

impl PickerDelegate {
    fn new(answer: Answer) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Asked(RefCell::new(Some(answer))));
        unsafe { msg_send![super(this), init] }
    }

    fn answer(&self, paths: Vec<PathBuf>) {
        if let Some(answer) = self.ivars().0.borrow_mut().take() {
            let _ = answer.send(paths);
        }
    }
}

thread_local! {
    // a picker only borrows its delegate, so the one on screen is kept here until the next takes its place
    static DELEGATE: RefCell<Option<Retained<PickerDelegate>>> = const { RefCell::new(None) };
}

fn app() -> Option<Retained<AnyObject>> {
    unsafe { msg_send![class!(UIApplication), sharedApplication] }
}

pub fn keep_lit(on: bool) {
    if let Some(app) = app() {
        let _: () = unsafe { msg_send![&*app, setIdleTimerDisabled: on] };
    }
}

// the screen on top, which is the one that can put another over itself
fn top_screen() -> Option<Retained<AnyObject>> {
    let app = app()?;
    let key: Option<Retained<AnyObject>> = unsafe { msg_send![&*app, keyWindow] };
    let window = key.or_else(|| {
        let windows: Retained<NSArray<AnyObject>> = unsafe { msg_send![&*app, windows] };
        windows.firstObject()
    })?;
    let root: Option<Retained<AnyObject>> = unsafe { msg_send![&*window, rootViewController] };
    let mut top = root?;
    loop {
        let over: Option<Retained<AnyObject>> = unsafe { msg_send![&*top, presentedViewController] };
        match over {
            Some(over) => top = over,
            None => return Some(top),
        }
    }
}

// shows a picker made on the main thread, answering with nothing when it can't
fn show(answer: Answer, make: impl FnOnce(Allocated<AnyObject>) -> Option<Retained<AnyObject>>) {
    let Some(screen) = top_screen() else { return };
    let blank: Allocated<AnyObject> = unsafe { msg_send![class!(UIDocumentPickerViewController), alloc] };
    let Some(picker) = make(blank) else { return };
    let delegate = PickerDelegate::new(answer);
    unsafe {
        let _: () = msg_send![&*picker, setDelegate: &*delegate];
        let _: () = msg_send![&*screen, presentViewController: &*picker, animated: true, completion: None::<&DynBlock<dyn Fn()>>];
    }
    DELEGATE.with(|kept| *kept.borrow_mut() = Some(delegate));
}

// files from the files app, already copied somewhere this app can read until it closes
pub async fn pick(extensions: &[&str], several: bool) -> Vec<PathBuf> {
    let (answer, picked) = oneshot::channel();
    let extensions: Vec<String> = extensions.iter().map(|e| e.to_string()).collect();
    DispatchQueue::main().exec_async(move || {
        show(answer, |blank| {
            let kind = |extension: &String| -> Option<Retained<AnyObject>> { unsafe { msg_send![class!(UTType), typeWithFilenameExtension: &*NSString::from_str(extension)] } };
            let kinds: Vec<Retained<AnyObject>> = extensions.iter().filter_map(kind).collect();
            let kinds = NSArray::from_retained_slice(&kinds);
            let picker: Option<Retained<AnyObject>> = unsafe { msg_send![blank, initForOpeningContentTypes: &*kinds, asCopy: true] };
            if let Some(picker) = &picker {
                let _: () = unsafe { msg_send![&**picker, setAllowsMultipleSelection: several] };
            }
            picker
        });
    });
    picked.await.unwrap_or_default()
}

// lets people choose where in the files app a copy of this file goes, true when it was saved
pub async fn export(file: &Path) -> bool {
    let (answer, saved) = oneshot::channel();
    let path = file.to_string_lossy().into_owned();
    DispatchQueue::main().exec_async(move || {
        show(answer, |blank| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
            let urls = NSArray::from_retained_slice(&[url]);
            unsafe { msg_send![blank, initForExportingURLs: &*urls, asCopy: true] }
        });
    });
    !saved.await.unwrap_or_default().is_empty()
}

fn open_link(link: &str) -> bool {
    let link = link.to_string();
    DispatchQueue::main().exec_async(move || {
        let (Some(app), Some(url)) = (app(), NSURL::URLWithString(&NSString::from_str(&link))) else { return };
        let options = NSDictionary::<AnyObject, AnyObject>::new();
        let _: () = unsafe { msg_send![&*app, openURL: &*url, options: &*options, completionHandler: None::<&DynBlock<dyn Fn(Bool)>>] };
    });
    true
}
