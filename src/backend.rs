//! Minimal native runner: winit window + egui-winit input + CPU rendering via softbuffer (GDI).
//! Replaces eframe so that no OpenGL/Direct3D driver gets loaded into the process.

use crate::raster::{self, Target, Textures};
use egui::{ViewportBuilder, ViewportId};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

pub trait App {
    /// Non-UI work (draining channels, timers). Called before every `ui`.
    fn logic(&mut self, ctx: &egui::Context);
    fn ui(&mut self, ui: &mut egui::Ui);
    fn on_exit(&mut self) {}
    /// Where the window was last time.
    fn placement(&self) -> Option<Placement> {
        None
    }
    /// Where the window is as it closes (called before `on_exit`).
    fn save_placement(&mut self, _p: Placement) {}
    /// Asked when the window's close button is pressed; false keeps the window open.
    fn can_close(&mut self) -> bool {
        true
    }
    /// The app wants to close (after `can_close` said no and the user then confirmed).
    fn wants_exit(&self) -> bool {
        false
    }
}

/// A window's normal position and size (left, top, right, bottom) and whether it's maximized.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Placement {
    pub rect: [i32; 4],
    pub maximized: bool,
}

/// Windows' own window placement calls: they remember the size under a maximized window, and
/// bring a window back on screen if its monitor is gone.
mod place {
    use super::Placement;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[repr(C)]
    #[derive(Default)]
    struct WindowPlacement {
        length: u32,
        flags: u32,
        show: u32,
        min: [i32; 2],
        max: [i32; 2],
        rect: [i32; 4],
    }
    const SHOW_NORMAL: u32 = 1;
    const SHOW_MINIMIZED: u32 = 2;
    const SHOW_MAXIMIZED: u32 = 3;
    const RESTORE_TO_MAXIMIZED: u32 = 2;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowPlacement(w: isize, p: *mut WindowPlacement) -> i32;
        fn SetWindowPlacement(w: isize, p: *const WindowPlacement) -> i32;
        fn FindWindowExW(parent: isize, after: isize, class: *const u16, title: *const u16) -> isize;
    }

    fn read(w: isize) -> Option<Placement> {
        let mut p = WindowPlacement { length: size_of::<WindowPlacement>() as u32, ..Default::default() };
        // SAFETY: `p` is a valid WINDOWPLACEMENT with its length set; a bad handle just fails
        (unsafe { GetWindowPlacement(w, &mut p) } != 0).then_some(Placement {
            rect: p.rect,
            maximized: p.show == SHOW_MAXIMIZED || (p.show == SHOW_MINIMIZED && p.flags & RESTORE_TO_MAXIMIZED != 0),
        })
    }

    fn handle(w: &winit::window::Window) -> Option<isize> {
        match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    pub fn get(w: &winit::window::Window) -> Option<Placement> {
        read(handle(w)?)
    }

    pub fn set(w: &winit::window::Window, p: Placement) {
        let Some(h) = handle(w) else { return };
        let wp = WindowPlacement {
            length: size_of::<WindowPlacement>() as u32,
            flags: 0,
            show: if p.maximized { SHOW_MAXIMIZED } else { SHOW_NORMAL },
            min: [-1; 2],
            max: [-1; 2],
            rect: p.rect,
        };
        // SAFETY: our own window, and a valid WINDOWPLACEMENT with its length set
        unsafe { SetWindowPlacement(h, &wp) };
    }

    /// Moves `p` down and right while another window already sits exactly there, so a second
    /// spreadsheet doesn't cover the first.
    pub fn cascade(w: &winit::window::Window, mut p: Placement) -> Placement {
        let Some(me) = handle(w) else { return p };
        let class: Vec<u16> = "Window Class\0".encode_utf16().collect(); // winit's
        let mut taken = vec![];
        let mut other = 0;
        for _ in 0..64 {
            // SAFETY: the class name is null-terminated, and no title is given
            other = unsafe { FindWindowExW(0, other, class.as_ptr(), std::ptr::null()) };
            if other == 0 {
                break;
            }
            if other != me {
                taken.extend(read(other).map(|o| o.rect));
            }
        }
        while !p.maximized && taken.contains(&p.rect) {
            p.rect = p.rect.map(|v| v + 32);
        }
        p
    }
}

enum UserEvent {
    Repaint(Duration),
}

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    state: egui_winit::State,
    info: egui::ViewportInfo,
}

struct Runner<A: App, F: FnOnce(&egui::Context) -> A> {
    ctx: egui::Context,
    builder: ViewportBuilder,
    make: Option<F>,
    app: Option<A>,
    gfx: Option<Gfx>,
    textures: Textures,
    next_repaint: Option<Instant>,
    clear_color: u32,
    /// Checked once more on the first paint: moving to a monitor with another scale resizes it.
    place: Option<Placement>,
}

pub fn run<A: App, F: FnOnce(&egui::Context) -> A>(builder: ViewportBuilder, make: F) -> Result<(), String> {
    let builder = test_placement(builder);
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let ctx = egui::Context::default();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();
    ctx.set_request_repaint_callback(move |info| {
        let _ = proxy.send_event(UserEvent::Repaint(info.delay));
    });
    // Instant hover/press feedback; avoids a burst of animation frames on every mouse move.
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    // Draw circles as real geometry instead of sampling pre-rasterized discs from the atlas.
    ctx.tessellation_options_mut(|o| o.prerasterized_discs = false);
    let mut runner = Runner {
        ctx,
        builder,
        make: Some(make),
        app: None,
        gfx: None,
        textures: Textures::default(),
        next_repaint: None,
        clear_color: 0,
        place: None,
    };
    event_loop.run_app(&mut runner).map_err(|e| e.to_string())
}

impl<A: App, F: FnOnce(&egui::Context) -> A> Runner<A, F> {
    fn paint(&mut self) {
        let (Some(gfx), Some(app)) = (self.gfx.as_mut(), self.app.as_mut()) else { return };
        let window = gfx.window.clone();
        egui_winit::update_viewport_info(&mut gfx.info, &self.ctx, &window, false);
        let mut raw = gfx.state.take_egui_input(&window);
        raw.viewports.insert(ViewportId::ROOT, gfx.info.clone());

        let mut full = self.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx());
            app.ui(ui);
        });

        gfx.state.handle_platform_output(&window, full.platform_output);
        let mut repaint_delay = Duration::MAX;
        for (id, out) in full.viewport_output {
            if id != ViewportId::ROOT {
                continue;
            }
            let mut actions = vec![];
            egui_winit::process_viewport_commands(&self.ctx, &mut gfx.info, out.commands, &window, &mut actions);
            if actions.iter().any(|a| matches!(a, egui_winit::ActionRequested::Paste)) {
                let text = gfx.state.clipboard_text().unwrap_or_default().replace("\r\n", "\n");
                gfx.state.egui_input_mut().events.push(egui::Event::Paste(text));
                window.request_redraw();
            }
            repaint_delay = out.repaint_delay;
        }

        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                self.textures.set(*id, delta);
            }
        }

        let t0 = Instant::now();
        let size = window.inner_size();
        if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) {
            let prims = self.ctx.tessellate(full.shapes, full.pixels_per_point);
            if gfx.surface.resize(w, h).is_ok()
                && let Ok(mut buf) = gfx.surface.buffer_mut() {
                    let mut target = Target { buf: &mut buf, w: size.width as usize, h: size.height as usize };
                    raster::clear(&mut target, self.clear_color);
                    raster::paint(&mut target, &self.textures, &prims, full.pixels_per_point);
                    let _ = buf.present();
                }
        }

        if std::env::var_os("SHEETS_TRACE").is_some() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::config::data_dir().join("trace.log")) {
                let _ = writeln!(f, "{}x{} raster+present {:?}", size.width, size.height, t0.elapsed());
            }
        }
        for id in &full.textures_delta.free {
            self.textures.free(*id);
        }
        full.textures_delta.clear();

        if repaint_delay.is_zero() {
            window.request_redraw();
        } else if repaint_delay < Duration::from_secs(3600 * 24) {
            let t = Instant::now() + repaint_delay;
            self.next_repaint = Some(self.next_repaint.map_or(t, |n| n.min(t)));
        }
    }
}

impl<A: App, F: FnOnce(&egui::Context) -> A> ApplicationHandler<UserEvent> for Runner<A, F> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        if let Some(make) = self.make.take() {
            self.app = Some(make(&self.ctx));
        }
        // put back where it was last time; hidden until then, so it doesn't jump
        let testing = std::env::var_os("UI_TEST_POS").is_some();
        let place = self.app.as_ref().and_then(|a| a.placement()).filter(|_| !testing);
        let builder = if place.is_some() { self.builder.clone().with_visible(false) } else { self.builder.clone() };
        let window = match egui_winit::create_window(&self.ctx, el, &builder) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("failed to create window: {e}");
                el.exit();
                return;
            }
        };
        if let Some(p) = place {
            let p = place::cascade(&window, p);
            place::set(&window, p);
            window.set_visible(true);
            self.place = Some(p);
        }
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        let state = egui_winit::State::new(
            self.ctx.clone(),
            ViewportId::ROOT,
            el,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(8192),
        );
        let mut info = egui::ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &self.ctx, &window, true);
        window.request_redraw();
        self.gfx = Some(Gfx { window, surface, state, info });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        match &event {
            WindowEvent::RedrawRequested => {
                if let Some(p) = self.place.take().filter(|p| place::get(&gfx.window).is_some_and(|now| now.rect != p.rect)) {
                    place::set(&gfx.window, p);
                }
                let at = place::get(&gfx.window);
                self.paint();
                if let Some(app) = self.app.as_mut().filter(|a| a.wants_exit()) {
                    if let Some(p) = at {
                        app.save_placement(p);
                    }
                    app.on_exit();
                    el.exit();
                }
                return;
            }
            WindowEvent::CloseRequested => {
                if let Some(app) = self.app.as_mut() {
                    if !app.can_close() {
                        gfx.window.request_redraw();
                        return;
                    }
                    if let Some(p) = place::get(&gfx.window) {
                        app.save_placement(p);
                    }
                    app.on_exit();
                }
                el.exit();
                return;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                gfx.window.request_redraw();
            }
            _ => {}
        }
        let resp = gfx.state.on_window_event(&gfx.window, &event);
        if resp.repaint {
            gfx.window.request_redraw();
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, event: UserEvent) {
        let UserEvent::Repaint(delay) = event;
        let Some(gfx) = self.gfx.as_ref() else { return };
        if delay.is_zero() {
            gfx.window.request_redraw();
        } else if delay < Duration::from_secs(3600 * 24) {
            let t = Instant::now() + delay;
            self.next_repaint = Some(self.next_repaint.map_or(t, |n| n.min(t)));
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        match self.next_repaint {
            Some(t) if Instant::now() >= t => {
                self.next_repaint = None;
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
                el.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => el.set_control_flow(ControlFlow::WaitUntil(t)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// For automated testing only: `UI_TEST_POS=x,y` opens the window at that screen point
/// (e.g. on a second monitor) without taking focus, so tests don't get in the way.
fn test_placement(builder: ViewportBuilder) -> ViewportBuilder {
    let Ok(v) = std::env::var("UI_TEST_POS") else { return builder };
    let mut it = v.split(',').filter_map(|n| n.trim().parse::<f32>().ok());
    match (it.next(), it.next()) {
        (Some(x), Some(y)) => builder.with_position(egui::pos2(x, y)).with_active(false),
        _ => builder,
    }
}
