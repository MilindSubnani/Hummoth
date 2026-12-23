// the small windows that stay on top of everything, the mini player and the floating lyrics, drawn with the main window's renderer

use crate::shell::mini::{self, Kind};
use crate::{diag, gfx, pick_alpha_mode, pick_color_space, pick_surface_format, ui, window_icon, Running};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{ResizeDirection, Window, WindowId, WindowLevel};

// moving parts in a small window are drawn at most this often, with waiting for the screen left to the main one
const FRAME: Duration = Duration::from_millis(16);

pub struct Extra {
    pub kind: Kind,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    scene: gfx::Scene,
    ui: ui::Ui,
    // false when the system can't show through a window, and the lyrics get a dark panel instead
    see_through: bool,
    next: Option<Instant>,
    last: Instant,
}

impl Extra {
    fn open(r: &Running, event_loop: &ActiveEventLoop, kind: Kind) -> Result<Self, String> {
        let (size, least) = kind.sizes();
        let attrs = Window::default_attributes()
            .with_title(kind.title())
            .with_inner_size(LogicalSize::new(size.0, size.1))
            .with_min_inner_size(LogicalSize::new(least.0, least.1))
            .with_decorations(false)
            .with_transparent(kind == Kind::Lyrics)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_window_icon(window_icon());
        #[cfg(target_os = "windows")]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_skip_taskbar(true).with_undecorated_shadow(kind == Kind::Player)
        };
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| format!("Couldn't open the small window ({e})."))?);
        // the player starts in the bottom right corner, the lyrics along the bottom, both clear of the taskbar
        if let Some(screen) = window.current_monitor().or_else(|| event_loop.primary_monitor()) {
            let (area, at, own) = (screen.size(), screen.position(), window.outer_size());
            let gap = (28.0 * window.scale_factor()) as i32;
            let right = area.width as i32 - own.width as i32;
            let x = if kind == Kind::Player { right - gap } else { right / 2 };
            let up = if kind == Kind::Player { gap * 3 } else { gap * 8 };
            window.set_outer_position(PhysicalPosition::new(at.x + x.max(0), at.y + (area.height as i32 - own.height as i32 - up).max(0)));
        }
        let surface = r.gpu.instance.create_surface(window.clone()).map_err(|e| format!("Couldn't draw into the small window ({e})."))?;
        let caps = surface.get_capabilities(&r.gpu.adapter);
        let format = pick_surface_format(&caps).ok_or("The small window can't be drawn into.")?;
        let clear = wgpu::CompositeAlphaMode::PreMultiplied;
        let see_through = kind == Kind::Lyrics && caps.alpha_modes.contains(&clear);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: pick_color_space(&caps, format),
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoNoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: if see_through { clear } else { pick_alpha_mode(&caps) },
            view_formats: vec![],
        };
        crate::configure_surface(&surface, &r.gpu.device, &config);
        Ok(Self { kind, window, surface, config, scene: gfx::Scene::new(), ui: ui::Ui::new(), see_through, next: Some(Instant::now()), last: Instant::now() })
    }

    fn soon(&mut self) {
        self.next = Some(Instant::now());
    }
}

impl Running {
    // opens and closes the small windows to match what the shell wants, and draws the ones that are due
    pub fn tend_extras(&mut self, event_loop: &ActiveEventLoop) {
        for kind in [Kind::Player, Kind::Lyrics] {
            let open = self.extras.iter().position(|e| e.kind == kind);
            match (self.shell.mini.wants(kind), open) {
                (true, None) => match Extra::open(self, event_loop, kind) {
                    Ok(extra) => self.extras.push(extra),
                    Err(e) => {
                        diag::log(&e);
                        self.shell.mini.set(kind, false);
                    }
                },
                (false, Some(i)) => {
                    self.extras.remove(i);
                    self.dirty = true;
                }
                _ => {}
            }
        }
        let now = Instant::now();
        for i in 0..self.extras.len() {
            if self.extras[i].next.is_some_and(|at| now >= at) {
                self.draw_extra(i);
            }
        }
    }

    // when a small window next has something to draw
    pub fn next_extra(&self) -> Option<Instant> {
        self.extras.iter().filter_map(|e| e.next).min()
    }

    // something changed that every window may be showing
    pub fn wake_extras(&mut self) {
        self.extras.iter_mut().for_each(Extra::soon);
    }

    pub fn extra_event(&mut self, id: WindowId, event: &WindowEvent) {
        let Some(extra) = self.extras.iter_mut().find(|e| e.window.id() == id) else { return };
        let scale = extra.window.scale_factor();
        match event {
            WindowEvent::CloseRequested => self.shell.mini.set(extra.kind, false),
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                (extra.config.width, extra.config.height) = (size.width, size.height);
                crate::configure_surface(&extra.surface, &self.gpu.device, &extra.config);
            }
            WindowEvent::CursorMoved { position, .. } => extra.ui.input.moved((position.x / scale) as f32, (position.y / scale) as f32),
            WindowEvent::CursorLeft { .. } => extra.ui.input.left(),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let down = *state == ElementState::Pressed;
                let at = extra.ui.input.pointer.unwrap_or_default();
                let size = extra.window.inner_size().to_logical::<f32>(scale);
                // the corner resizes, and anywhere without a button drags the window along
                if down && at.0 > size.width - 14.0 && at.1 > size.height - 14.0 {
                    let _ = extra.window.drag_resize_window(ResizeDirection::SouthEast);
                } else if down && !extra.ui.over_interactive_at(at.0, at.1) {
                    let _ = extra.window.drag_window();
                } else {
                    extra.ui.pointer_button(down);
                }
            }
            WindowEvent::RedrawRequested | WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(false) => {}
            _ => return,
        }
        extra.soon();
    }

    fn draw_extra(&mut self, i: usize) {
        // the main window takes in covers and answers as it draws, so while it's hidden that happens here
        if self.is_hidden() {
            self.shell.pump(&self.gpu, &mut self.renderer);
        }
        let time = self.started.elapsed().as_secs_f32();
        let extra = &mut self.extras[i];
        extra.next = None;
        let size = extra.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let frame = match extra.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                (extra.config.width, extra.config.height) = (size.width, size.height);
                crate::configure_surface(&extra.surface, &self.gpu.device, &extra.config);
                extra.soon();
                return;
            }
            _ => {
                extra.next = Some(Instant::now() + Duration::from_millis(500));
                return;
            }
        };
        let now = Instant::now();
        let dt = (now - extra.last).as_secs_f32().min(0.1);
        extra.last = now;
        let scale = extra.window.scale_factor() as f32;
        let (w, h) = (size.width as f32 / scale, size.height as f32 / scale);
        extra.scene.begin(w, h, scale);
        extra.ui.begin(time, dt);
        let rest = mini::draw(&mut self.shell, &mut extra.ui, &mut extra.scene, &mut self.text, extra.kind, extra.see_through, w, h, time);
        let moving = extra.ui.end();
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.renderer.render(&self.gpu, &mut extra.scene, &mut self.text, size.width, size.height, Some((&view, extra.config.format, extra.config.color_space)));
        drop(view);
        self.gpu.queue.present(frame);
        extra.next = Some(now + if moving { FRAME } else { rest.max(FRAME) });
        if self.shell.window_request.is_some() {
            self.apply_window_request();
        }
        // a button here may have changed what the main window shows
        if extra_acted(&self.extras[i]) {
            self.dirty = true;
        }
    }
}

fn extra_acted(extra: &Extra) -> bool {
    extra.ui.input.pointer.is_some()
}
