//! Standalone `wgpu` preview binary for `kiseki`.
//!
//! Controls:
//! - `Space`: pause / resume simulation clock
//! - `Left` / `Right`: scrub time backward / forward (live deterministic time-reversibility)
//! - `R`: hot-reload `.dmk -> .kir`
//! - `Esc`: exit

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use kiseki_wgpu::{
    DEFAULT_SHOWCASE_DMK_PATH, SHOWCASE_DMK, ShowcaseHost, WgpuRenderer, orbit_camera,
};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const LOOP_DURATION_SECS: f64 = 7.5;

struct PreviewApp {
    host: ShowcaseHost,
    dmk_path: Option<PathBuf>,
    window: Option<Arc<Window>>,
    renderer: Option<WgpuRenderer>,
    sim_time: f64,
    orbit_angle: f64,
    paused: bool,
    last_frame: Instant,
}

impl PreviewApp {
    fn new(host: ShowcaseHost, dmk_path: Option<PathBuf>) -> Self {
        Self {
            host,
            dmk_path,
            window: None,
            renderer: None,
            sim_time: 0.0,
            orbit_angle: 0.4,
            paused: false,
            last_frame: Instant::now(),
        }
    }
}

impl ApplicationHandler for PreviewApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("kiseki — wgpu Preview Studio (Space: Pause, Left/Right: Scrub, R: Reload)");
        let Ok(window) = event_loop.create_window(attrs) else {
            event_loop.exit();
            return;
        };
        let window = Arc::new(window);
        match WgpuRenderer::new(Arc::clone(&window)) {
            Ok(renderer) => {
                self.renderer = Some(renderer);
                self.window = Some(window);
                self.last_frame = Instant::now();
            }
            Err(err) => {
                eprintln!("kiseki-wgpu initialization failed: {err}");
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(new_size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(new_size.width, new_size.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match code {
                        KeyCode::Escape => event_loop.exit(),
                        KeyCode::Space => self.paused = !self.paused,
                        KeyCode::ArrowLeft => {
                            self.sim_time = (self.sim_time - 0.15).rem_euclid(LOOP_DURATION_SECS);
                        }
                        KeyCode::ArrowRight => {
                            self.sim_time = (self.sim_time + 0.15).rem_euclid(LOOP_DURATION_SECS);
                        }
                        KeyCode::KeyR => {
                            let res = match &self.dmk_path {
                                Some(path) => self.host.reload_dmk_file(path),
                                None => self.host.reload_dmk(SHOWCASE_DMK),
                            };
                            if let Err(err) = res {
                                eprintln!("hot-reload failed: {err}");
                            } else {
                                self.sim_time = 0.0;
                            }
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - self.last_frame).as_secs_f64().min(0.1);
                self.last_frame = now;

                if !self.paused {
                    self.sim_time = (self.sim_time + dt) % LOOP_DURATION_SECS;
                    self.orbit_angle += dt * 0.35;
                }

                if let Some(renderer) = &mut self.renderer {
                    let camera = orbit_camera(self.orbit_angle, renderer.aspect());
                    match self.host.extract_export_batch(&camera, self.sim_time) {
                        Ok(batch) => {
                            if let Err(err) = renderer.render_batch(&camera, &batch) {
                                eprintln!("render error: {err}");
                            }
                        }
                        Err(err) => {
                            eprintln!("extraction error: {err}");
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

fn main() {
    let explicit_arg = std::env::args().nth(1).map(PathBuf::from);
    let default_path = PathBuf::from(DEFAULT_SHOWCASE_DMK_PATH);

    let (host, dmk_path) = if let Some(path) = explicit_arg {
        match ShowcaseHost::from_dmk_file(&path) {
            Ok(host) => (host, Some(path)),
            Err(err) => {
                eprintln!("failed to load '{}': {err}", path.display());
                std::process::exit(1);
            }
        }
    } else if default_path.exists() {
        match ShowcaseHost::from_dmk_file(&default_path) {
            Ok(host) => (host, Some(default_path)),
            Err(err) => {
                eprintln!("failed to load '{}': {err}", default_path.display());
                std::process::exit(1);
            }
        }
    } else {
        match ShowcaseHost::from_dmk(SHOWCASE_DMK) {
            Ok(host) => (host, None),
            Err(err) => {
                eprintln!("failed to compile bundled showcase .dmk: {err}");
                std::process::exit(1);
            }
        }
    };

    let Ok(event_loop) = EventLoop::new() else {
        eprintln!("failed to create winit event loop");
        std::process::exit(1);
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = PreviewApp::new(host, dmk_path);
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("event loop exited with error: {err}");
        std::process::exit(1);
    }
}
