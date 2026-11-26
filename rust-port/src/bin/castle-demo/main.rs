mod renderer;

use std::{error::Error, sync::Arc};

use renderer::Renderer;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};

type AppError = Box<dyn Error>;

fn main() -> Result<(), AppError> {
    let mut args = std::env::args().skip(1);
    let smoke = match (args.next().as_deref(), args.next()) {
        (None, None) => false,
        (Some("--smoke"), None) => true,
        _ => return Err("usage: castle-demo [--smoke]".into()),
    };
    let mut app = App {
        state: None,
        failure: None,
        frames_left: smoke.then_some(3),
    };
    EventLoop::new()?.run_app(&mut app)?;
    match app.failure {
        Some(error) => Err(error),
        None if app.frames_left.is_some_and(|left| left > 0) => {
            Err("demo exited before presenting all smoke-test frames".into())
        }
        None => Ok(()),
    }
}

struct App {
    state: Option<(Arc<Window>, Renderer)>,
    failure: Option<AppError>,
    frames_left: Option<usize>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let result = (|| -> Result<_, AppError> {
            let attributes = Window::default_attributes()
                .with_title("Castle Rust / wgpu")
                .with_inner_size(LogicalSize::new(800, 600));
            let window = Arc::new(event_loop.create_window(attributes)?);
            let renderer = pollster::block_on(Renderer::new(
                event_loop.owned_display_handle(),
                window.clone(),
            ))?;
            window.request_redraw();
            Ok((window, renderer))
        })();
        match result {
            Ok(state) => self.state = Some(state),
            Err(error) => {
                self.failure = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some((window, renderer)) = self.state.as_mut() else {
            return;
        };
        if window.id() != id {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed()
                    && event.logical_key == Key::Named(NamedKey::Escape) =>
            {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                renderer.resize(size);
                window.request_redraw();
            }
            WindowEvent::Occluded(false) => window.request_redraw(),
            WindowEvent::RedrawRequested => match renderer.draw(window) {
                Ok(frame) => {
                    if frame.presented
                        && let Some(left) = self.frames_left.as_mut()
                    {
                        *left -= 1;
                        if *left == 0 {
                            println!("Presented 3 frames on {}", renderer.adapter_name());
                            event_loop.exit();
                            return;
                        }
                    }
                    if frame.redraw {
                        window.request_redraw();
                    }
                }
                Err(error) => {
                    self.failure = Some(error);
                    event_loop.exit();
                }
            },
            _ => {}
        }
    }
}
