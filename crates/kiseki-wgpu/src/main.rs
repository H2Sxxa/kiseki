//! Standalone `wgpu` preview binary for `kiseki`.
//!
//! Controls:
//! - `Space`: pause / resume simulation clock
//! - `Left` / `Right`: scrub time backward / forward (live deterministic time-reversibility)
//! - `R`: hot-reload `.dmk -> .kir`
//! - `Esc`: exit

use std::sync::Arc;
use std::time::Instant;

use kiseki_wgpu::{SHOWCASE_DMK, ShowcaseHost, WgpuRenderer, orbit_camera};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const LOOP_DURATION_SECS: f64 = 7.5;

struct PreviewApp {
    host: ShowcaseHost,
    window: Option<Arc<Window>>,
    renderer: Option<WgpuRenderer>,
    sim_time: f64,
    orbit_angle: f64,
    paused: bool,
    last_frame: Instant,
}

impl PreviewApp {
    fn new(host: ShowcaseHost) -> Self {
        Self {
            host,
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
                            if let Err(err) = self.host.reload_dmk(SHOWCASE_DMK) {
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
    let host = match ShowcaseHost::from_dmk(SHOWCASE_DMK) {
        Ok(host) => host,
        Err(err) => {
            eprintln!("failed to compile showcase .dmk: {err}");
            std::process::exit(1);
        }
    };

    let Ok(event_loop) = EventLoop::new() else {
        eprintln!("failed to create winit event loop");
        std::process::exit(1);
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = PreviewApp::new(host);
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("event loop exited with error: {err}");
        std::process::exit(1);
    }
}
