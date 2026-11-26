mod profiling;
mod renderer;
mod scene;

use std::{error::Error, sync::Arc};

use profiling::{Benchmark, FpsCounter};
use renderer::Renderer;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};

type AppError = Box<dyn Error>;

const WINDOW_TITLE: &str = "Castle Rust / wgpu";
const USAGE: &str = "castle-demo [--instances N] [--size WIDTHxHEIGHT] [--no-vsync] [--no-culling] [--no-instancing] [--smoke | --benchmark FRAMES]";

struct Options {
    instances: u32,
    size: Option<PhysicalSize<u32>>,
    culling: bool,
    batched: bool,
    no_vsync: bool,
    smoke: bool,
    benchmark: Option<usize>,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Self>, AppError> {
        let mut options = Self {
            instances: 1,
            size: None,
            culling: true,
            batched: true,
            no_vsync: false,
            smoke: false,
            benchmark: None,
        };
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--help" | "-h" => return Ok(None),
                "--instances" => options.instances = parse_count(args.next(), 100_000)? as u32,
                "--benchmark" => options.benchmark = Some(parse_count(args.next(), 100_000)?),
                "--size" => {
                    let dimensions = args.next().ok_or("--size expects WIDTHxHEIGHT")?;
                    let (width, height) = dimensions
                        .split_once('x')
                        .ok_or("--size expects WIDTHxHEIGHT")?;
                    let width = parse_count(Some(width), 4096)? as u32;
                    let height = parse_count(Some(height), 4096)? as u32;
                    options.size = Some(PhysicalSize::new(width, height));
                }
                "--no-culling" => options.culling = false,
                "--no-instancing" => options.batched = false,
                "--no-vsync" => options.no_vsync = true,
                "--smoke" => options.smoke = true,
                _ => return Err(format!("unknown option {arg}; usage: {USAGE}").into()),
            }
        }
        if options.smoke && options.benchmark.is_some() {
            return Err("--smoke and --benchmark are mutually exclusive".into());
        }
        Ok(Some(options))
    }
}

fn parse_count(value: Option<impl AsRef<str>>, max: usize) -> Result<usize, AppError> {
    value
        .and_then(|value| value.as_ref().parse::<usize>().ok())
        .filter(|number| (1..=max).contains(number))
        .ok_or_else(|| format!("expected a positive integer up to {max}").into())
}

fn main() -> Result<(), AppError> {
    let Some(options) = Options::parse(std::env::args().skip(1))? else {
        println!("{USAGE}");
        return Ok(());
    };
    let mut app = App {
        state: None,
        failure: None,
        frames_left: options.smoke.then_some(3),
        benchmark: options.benchmark.map(Benchmark::new),
        fps_counter: (!options.smoke && options.benchmark.is_none()).then(FpsCounter::default),
        options,
    };
    EventLoop::new()?.run_app(&mut app)?;
    match app.failure {
        Some(error) => Err(error),
        None if app.frames_left.is_some_and(|left| left > 0) => {
            Err("demo exited before presenting all smoke-test frames".into())
        }
        None if app.benchmark.is_some() => {
            Err("demo exited before completing the benchmark".into())
        }
        None => Ok(()),
    }
}

struct App {
    state: Option<(Arc<Window>, Renderer)>,
    failure: Option<AppError>,
    frames_left: Option<usize>,
    benchmark: Option<Benchmark>,
    fps_counter: Option<FpsCounter>,
    options: Options,
}

impl App {
    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<(), AppError> {
        let Some((window, renderer)) = self.state.as_mut() else {
            return Ok(());
        };
        let measurement_frame = self
            .benchmark
            .as_ref()
            .and_then(Benchmark::measurement_frame);
        let frame = renderer.draw(window, measurement_frame)?;
        if let Some(shown_at) = frame.shown_at {
            if let Some(left) = self.frames_left.as_mut() {
                *left -= 1;
                if *left == 0 {
                    println!("Presented 3 frames on {}", renderer.adapter_name());
                    event_loop.exit();
                    return Ok(());
                }
            }
            if let Some(benchmark) = self.benchmark.as_mut()
                && benchmark.record(shown_at, frame.cpu_timing)
            {
                renderer.print_benchmark_scene();
                benchmark.print(renderer.finish_gpu_timing()?);
                self.benchmark = None;
                event_loop.exit();
                return Ok(());
            }
            if let Some(counter) = self.fps_counter.as_mut()
                && let Some(fps) = counter.record(shown_at)
            {
                let mode = if renderer.vsync_is_disabled() {
                    " | VSync off"
                } else {
                    ""
                };
                window.set_title(&format!("{WINDOW_TITLE} | {fps:.0} FPS{mode}"));
            }
        } else if !frame.redraw
            && let Some(counter) = self.fps_counter.as_mut()
        {
            *counter = FpsCounter::default();
        }
        if frame.redraw {
            window.request_redraw();
        }
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let result = (|| -> Result<_, AppError> {
            let attributes = Window::default_attributes()
                .with_title(WINDOW_TITLE)
                .with_resizable(self.benchmark.is_none());
            let attributes = match (self.options.size, self.benchmark.is_some()) {
                (Some(size), _) => attributes.with_inner_size(size),
                (None, true) => attributes.with_inner_size(PhysicalSize::new(800, 600)),
                (None, false) => attributes.with_inner_size(LogicalSize::new(800, 600)),
            };
            let window = Arc::new(event_loop.create_window(attributes)?);
            let renderer = pollster::block_on(Renderer::new(
                event_loop.owned_display_handle(),
                window.clone(),
                &self.options,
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
                if (size.width == 0 || size.height == 0)
                    && let Some(counter) = self.fps_counter.as_mut()
                {
                    *counter = FpsCounter::default();
                }
                renderer.resize(size);
                window.request_redraw();
            }
            WindowEvent::Occluded(false) => window.request_redraw(),
            WindowEvent::Occluded(true) => {
                if let Some(counter) = self.fps_counter.as_mut() {
                    *counter = FpsCounter::default();
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(error) = self.redraw(event_loop) {
                    self.failure = Some(error);
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }
}
