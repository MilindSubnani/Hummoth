// tells the phone's or the computer's own screen reader what's on the screen, and passes on what it asks for

use crate::ui::spoken::Named;
use crate::ui::Ui;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(any(windows, target_os = "ios")), allow(dead_code))]
pub enum Ask {
    Press(u64),
    // a slider up or down a step
    Nudge(u64, f32),
    // the reader moved on to this, which should be somewhere it can be seen
    Look(u64),
}

static ASKED: Mutex<Vec<Ask>> = Mutex::new(Vec::new());

#[cfg(any(windows, target_os = "ios"))]
fn ask(what: Ask) {
    if let Ok(mut asked) = ASKED.lock() {
        asked.push(what);
    }
}

pub fn answer(ui: &mut Ui) {
    for what in ASKED.lock().map(|mut a| std::mem::take(&mut *a)).unwrap_or_default() {
        match what {
            Ask::Press(id) => ui.poke(id),
            Ask::Nudge(id, by) => ui.nudge(id, by),
            Ask::Look(id) => ui.bring(id),
        }
    }
}

pub use own::Reader;

#[cfg(windows)]
mod own {
    use super::*;
    use crate::backend::Wake;
    use crate::ui::spoken::Does;
    use accesskit::{Action, ActionHandler, ActionRequest, ActivationHandler, Live, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
    use accesskit_windows::{SubclassingAdapter, HWND};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    const ROOT: NodeId = NodeId(1);
    const NEWS: NodeId = NodeId(2);

    pub struct Reader {
        adapter: SubclassingAdapter,
        listening: Arc<AtomicBool>,
        told: Option<(Vec<Named>, Option<u64>, String, f32)>,
    }

    struct Started(Arc<AtomicBool>, Wake);

    impl ActivationHandler for Started {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            self.0.store(true, Ordering::Relaxed);
            (self.1)();
            None
        }
    }

    struct Asking(Wake);

    impl ActionHandler for Asking {
        fn do_action(&mut self, r: ActionRequest) {
            let id = r.target_node.0;
            ask(match r.action {
                Action::Click => Ask::Press(id),
                Action::Increment => Ask::Nudge(id, 1.0),
                Action::Decrement => Ask::Nudge(id, -1.0),
                Action::Focus | Action::ScrollIntoView => Ask::Look(id),
                _ => return,
            });
            (self.0)();
        }
    }

    impl Reader {
        // the window mustn't be showing yet
        pub fn new(window: *mut core::ffi::c_void, wake: Wake) -> Self {
            let listening = Arc::new(AtomicBool::new(false));
            let adapter = SubclassingAdapter::new(HWND(window), Started(listening.clone(), wake.clone()), Asking(wake));
            Self { adapter, listening, told: None }
        }

        pub fn listening(&self) -> bool {
            self.listening.load(Ordering::Relaxed)
        }

        pub fn tell(&mut self, all: Vec<Named>, on: Option<u64>, news: &str, scale: f32) {
            let now = (all, on, news.to_string(), scale);
            if self.told.as_ref() == Some(&now) {
                return;
            }
            let (all, on, news, scale) = self.told.insert(now);
            let events = self.adapter.update_if_active(|| tree(all, *on, news, *scale));
            if let Some(events) = events {
                events.raise();
            }
        }
    }

    fn tree(all: &[Named], on: Option<u64>, news: &str, scale: f32) -> TreeUpdate {
        let mut nodes: Vec<(NodeId, Node)> = Vec::with_capacity(all.len() + 2);
        let mut seen = std::collections::HashSet::new();
        for n in all.iter().filter(|n| n.id > 2 && seen.insert(n.id)) {
            let mut node = Node::new(match n.does {
                Does::Type => Role::TextInput,
                Does::Slide => Role::Slider,
                _ => Role::Button,
            });
            node.set_label(n.words.as_str());
            let at = |v: f32| (v * scale) as f64;
            node.set_bounds(accesskit::Rect { x0: at(n.rect.x), y0: at(n.rect.y), x1: at(n.rect.right()), y1: at(n.rect.bottom()) });
            node.add_action(Action::Focus);
            if n.does == Does::Slide {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            } else {
                node.add_action(Action::Click);
            }
            nodes.push((NodeId(n.id), node));
        }
        let focus = on.filter(|on| nodes.iter().any(|n| n.0 .0 == *on)).map_or(ROOT, NodeId);
        let mut said = Node::new(Role::Label);
        said.set_value(news);
        said.set_live(Live::Polite);
        let mut root = Node::new(Role::Window);
        root.set_label("Hummoth");
        root.set_children(nodes.iter().map(|n| n.0).chain([NEWS]).collect::<Vec<_>>());
        nodes.push((NEWS, said));
        nodes.push((ROOT, root));
        TreeUpdate { nodes, tree: Some(TreeInfo::new(ROOT)), tree_id: TreeId::ROOT, focus }
    }
}

#[cfg(target_os = "ios")]
mod own {
    use super::*;
    use crate::ui::spoken::Does;
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{define_class, extern_class, msg_send, AnyThread, DefinedClass};
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    #[link(name = "UIKit", kind = "framework")]
    extern "C" {
        static UIAccessibilityLayoutChangedNotification: u32;
        static UIAccessibilityAnnouncementNotification: u32;
        fn UIAccessibilityPostNotification(what: u32, about: *const AnyObject);
    }

    const BUTTON: u64 = 1;
    const ADJUSTABLE: u64 = 1 << 12;

    extern_class!(
        #[unsafe(super(NSObject))]
        #[name = "UIAccessibilityElement"]
        struct Element;
    );

    #[derive(Default)]
    pub struct Spot {
        id: Cell<u64>,
        slides: Cell<bool>,
    }

    define_class!(
        // SAFETY: an accessibility element asks nothing of its subclasses, and this one has no Drop of its own
        #[unsafe(super(Element))]
        #[name = "HummothSpoken"]
        #[ivars = Spot]
        struct Spoken;

        impl Spoken {
            #[unsafe(method(accessibilityActivate))]
            fn activate(&self) -> bool {
                ask(Ask::Press(self.ivars().id.get()));
                true
            }

            #[unsafe(method(accessibilityIncrement))]
            fn more(&self) {
                ask(Ask::Nudge(self.ivars().id.get(), 1.0));
            }

            #[unsafe(method(accessibilityDecrement))]
            fn less(&self) {
                ask(Ask::Nudge(self.ivars().id.get(), -1.0));
            }

            #[unsafe(method(accessibilityElementDidBecomeFocused))]
            fn looked_at(&self) {
                ask(Ask::Look(self.ivars().id.get()));
            }
        }
    );

    #[derive(Default)]
    pub struct Reader {
        view: RefCell<Option<Retained<AnyObject>>>,
        elements: HashMap<u64, Retained<Spoken>>,
        told: Vec<Named>,
        news: String,
    }

    impl Reader {
        pub fn new(view: *mut core::ffi::c_void) -> Self {
            // SAFETY: winit hands over its own live view, and this runs on the thread it belongs to
            Self { view: RefCell::new(unsafe { Retained::retain(view.cast()) }), ..Self::default() }
        }

        pub fn listening(&self) -> bool {
            crate::device::said().reading
        }

        pub fn tell(&mut self, all: Vec<Named>, _on: Option<u64>, news: &str, scale: f32) {
            let view = self.view.borrow().clone();
            let Some(view) = view else { return };
            if news != self.news {
                self.news = news.to_string();
                if !news.is_empty() {
                    let words = NSString::from_str(news);
                    unsafe { UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, (&*words as *const NSString).cast()) };
                }
            }
            if all == self.told {
                return;
            }
            let ids = |l: &[Named]| l.iter().map(|n| n.id).collect::<Vec<_>>();
            let moved_on = ids(&all) != ids(&self.told);
            self.told = all;
            // the same thing keeps the same element, or the reader would lose its place every time something moves
            let mut before = std::mem::take(&mut self.elements);
            let mut list = Vec::with_capacity(self.told.len());
            for n in &self.told {
                if self.elements.contains_key(&n.id) {
                    continue;
                }
                let element = before.remove(&n.id).unwrap_or_else(|| {
                    let made: Allocated<Spoken> = Spoken::alloc();
                    let made = made.set_ivars(Spot::default());
                    unsafe { msg_send![super(made), initWithAccessibilityContainer: &*view] }
                });
                element.ivars().id.set(n.id);
                element.ivars().slides.set(n.does == Does::Slide);
                let r = NSRect::new(NSPoint::new((n.rect.x * scale) as f64, (n.rect.y * scale) as f64), NSSize::new((n.rect.w * scale) as f64, (n.rect.h * scale) as f64));
                let words = NSString::from_str(&n.words);
                let traits = if n.does == Does::Slide { ADJUSTABLE } else { BUTTON };
                unsafe {
                    let _: () = msg_send![&*element, setAccessibilityLabel: &*words];
                    let _: () = msg_send![&*element, setAccessibilityTraits: traits];
                    let _: () = msg_send![&*element, setAccessibilityFrameInContainerSpace: r];
                }
                list.push(element.clone());
                self.elements.insert(n.id, element);
            }
            let list = NSArray::from_retained_slice(&list);
            unsafe {
                let _: () = msg_send![&*view, setIsAccessibilityElement: false];
                let _: () = msg_send![&*view, setAccessibilityElements: &*list];
                if moved_on {
                    UIAccessibilityPostNotification(UIAccessibilityLayoutChangedNotification, std::ptr::null());
                }
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "ios")))]
mod own {
    use super::*;

    // the other systems have no build of their own
    #[derive(Default)]
    pub struct Reader;

    impl Reader {
        pub fn listening(&self) -> bool {
            crate::device::said().reading
        }

        pub fn tell(&mut self, _all: Vec<Named>, _on: Option<u64>, _news: &str, _scale: f32) {}
    }
}
