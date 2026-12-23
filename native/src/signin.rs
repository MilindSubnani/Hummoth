// youtube music's own sign-in page in a small window. it's a program run of its own, so a web page going wrong can't take the player with it, and all it leaves behind is the account file

use mochy_core::youtube::account;
use std::path::Path;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};
use wry::{WebContext, WebView, WebViewBuilder};

pub const PAGE: &str = "https://accounts.google.com/ServiceLogin?service=youtube&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26next%3Dhttps%253A%252F%252Fmusic.youtube.com%252F";
pub const SITE: &str = "https://music.youtube.com/";
const LOOK_EVERY: Duration = Duration::from_millis(800);

struct SignIn<'a> {
    // dropped in this order, the page before the window it's in
    web: Option<WebView>,
    window: Option<Window>,
    context: WebContext,
    page: &'a str,
    site: &'a str,
    keep_in: &'a Path,
    next_look: Instant,
    result: Result<bool, String>,
}

impl SignIn<'_> {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), String> {
        let look = Window::default_attributes().with_title("Sign in to YouTube Music").with_inner_size(winit::dpi::LogicalSize::new(520.0, 720.0));
        let window = events.create_window(look).map_err(|e| e.to_string())?;
        let web = WebViewBuilder::new_with_web_context(&mut self.context).with_url(self.page).build(&window).map_err(|e| e.to_string())?;
        (self.window, self.web) = (Some(window), Some(web));
        Ok(())
    }

    // whether the page has finished signing someone in, and if so their cookies are kept
    fn look(&mut self) -> Result<bool, String> {
        let Some(web) = &self.web else { return Ok(false) };
        let all = web.cookies_for_url(self.site).map_err(|e| e.to_string())?;
        let Some(found) = account::from_page(all.iter().map(|c| (c.name().to_string(), c.value().to_string()))) else { return Ok(false) };
        account::keep(self.keep_in, Some(&found)).map_err(|e| e.to_string())?;
        Ok(true)
    }
}

impl ApplicationHandler for SignIn<'_> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.window.is_none() {
            if let Err(e) = self.open(events) {
                self.result = Err(e);
                events.exit();
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            events.exit();
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let now = Instant::now();
        if now >= self.next_look {
            self.next_look = now + LOOK_EVERY;
            match self.look() {
                Ok(false) => {}
                done => {
                    self.result = done;
                    return events.exit();
                }
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.next_look));
    }
}

// true once someone has signed in, false when they closed the window first
pub fn run(page: &str, site: &str, keep_in: &Path) -> Result<bool, String> {
    // the page's own storage goes when the window does, so the browser part doesn't stay signed in by itself
    let scratch = std::env::temp_dir().join(format!("hummoth-sign-in-{}", std::process::id()));
    let events = EventLoop::new().map_err(|e| e.to_string())?;
    let mut app = SignIn { web: None, window: None, context: WebContext::new(Some(scratch.clone())), page, site, keep_in, next_look: Instant::now() + LOOK_EVERY, result: Ok(false) };
    events.run_app(&mut app).map_err(|e| e.to_string())?;
    let result = std::mem::replace(&mut app.result, Ok(false));
    drop(app);
    let _ = std::fs::remove_dir_all(scratch);
    result
}
