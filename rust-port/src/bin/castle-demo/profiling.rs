use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

const QUERY_BYTES: wgpu::BufferAddress = size_of::<[u64; 2]>() as wgpu::BufferAddress;
const WARMUP_FRAMES: u32 = 60;
const GPU_SAMPLE_INTERVAL: usize = 8;

#[derive(Default)]
pub struct FpsCounter {
    started: Option<Instant>,
    frames: u32,
}

impl FpsCounter {
    pub fn record(&mut self, shown_at: Instant) -> Option<f64> {
        let Some(started) = self.started else {
            self.started = Some(shown_at);
            return None;
        };

        self.frames += 1;
        let interval = shown_at - started;
        if interval < Duration::from_millis(500) {
            return None;
        }

        let fps = f64::from(self.frames) / interval.as_secs_f64();
        self.started = Some(shown_at);
        self.frames = 0;
        Some(fps)
    }
}

#[derive(Clone, Copy)]
pub struct CpuTiming {
    pub acquire: Duration,
    pub encode: Duration,
}

pub struct Benchmark {
    limit: usize,
    warmup: u32,
    last_frame: Option<Instant>,
    frame_intervals: Vec<f64>,
    acquire: Vec<f64>,
    encode: Vec<f64>,
}

impl Benchmark {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            warmup: WARMUP_FRAMES,
            last_frame: None,
            frame_intervals: Vec::with_capacity(limit),
            acquire: Vec::with_capacity(limit),
            encode: Vec::with_capacity(limit),
        }
    }

    pub fn measurement_frame(&self) -> Option<usize> {
        (self.warmup == 0).then_some(self.frame_intervals.len())
    }

    pub fn record(&mut self, shown_at: Instant, cpu: Option<CpuTiming>) -> bool {
        let previous = self.last_frame.replace(shown_at);
        if self.warmup > 0 {
            self.warmup -= 1;
            return false;
        }
        let (Some(previous), Some(cpu)) = (previous, cpu) else {
            return false;
        };
        self.frame_intervals.push(ms(shown_at - previous));
        self.acquire.push(ms(cpu.acquire));
        self.encode.push(ms(cpu.encode));
        self.frame_intervals.len() == self.limit
    }

    pub fn print(&mut self, gpu: Option<Vec<f64>>) {
        let fps = 1000.0 * self.limit as f64 / self.frame_intervals.iter().sum::<f64>();
        println!(
            "{} measured frames after {} warm-up frames; {:.1} FPS",
            self.limit, WARMUP_FRAMES, fps
        );
        print_samples("Frame interval", &mut self.frame_intervals);
        print_samples("Surface acquire", &mut self.acquire);
        print_samples("CPU encode + submit", &mut self.encode);
        match gpu {
            Some(mut samples) if !samples.is_empty() => {
                print_samples("GPU render pass", &mut samples)
            }
            _ => println!("GPU render pass: unavailable"),
        }
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn print_samples(label: &str, values: &mut [f64]) {
    values.sort_unstable_by(f64::total_cmp);
    let percentile = |percent: usize| values[(values.len() * percent).div_ceil(100) - 1];
    println!(
        "{label}: p50 {:.3} ms, p95 {:.3} ms ({} samples)",
        percentile(50),
        percentile(95),
        values.len()
    );
}

type ReadbackResult = (usize, Result<(), wgpu::BufferAsyncError>);

pub struct GpuProfiler {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    slots: [ReadbackSlot; 4],
    sender: Sender<ReadbackResult>,
    receiver: Receiver<ReadbackResult>,
    timestamp_period: f64,
    samples_ms: Vec<f64>,
}

struct ReadbackSlot {
    buffer: wgpu::Buffer,
    busy: bool,
}

impl GpuProfiler {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("Render pass timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Resolved GPU timestamps"),
            size: QUERY_BYTES,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let slots = std::array::from_fn(|_| ReadbackSlot {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU timestamp readback"),
                size: QUERY_BYTES,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            busy: false,
        });
        let (sender, receiver) = mpsc::channel();
        Self {
            queries,
            resolve,
            slots,
            sender,
            receiver,
            timestamp_period: f64::from(queue.get_timestamp_period()),
            samples_ms: Vec::new(),
        }
    }

    pub fn sample_slot(&mut self, device: &wgpu::Device, frame_index: usize) -> Option<usize> {
        if !frame_index.is_multiple_of(GPU_SAMPLE_INTERVAL) {
            return None;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        self.collect();
        self.slots.iter().position(|slot| !slot.busy)
    }

    pub fn timestamp_writes(&self) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(0),
            end_of_pass_write_index: Some(1),
        }
    }

    pub fn read_after_submit(&mut self, encoder: &mut wgpu::CommandEncoder, index: usize) {
        let slot = &mut self.slots[index];
        slot.busy = true;
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &slot.buffer, 0, QUERY_BYTES);
        let sender = self.sender.clone();
        encoder.map_buffer_on_submit(&slot.buffer, wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send((index, result));
        });
    }

    fn collect(&mut self) {
        for (index, result) in self.receiver.try_iter() {
            let slot = &mut self.slots[index];
            if result.is_ok() {
                let mapped = slot.buffer.slice(..).get_mapped_range();
                let [start, end] = bytemuck::pod_read_unaligned::<[u64; 2]>(&mapped);
                drop(mapped);
                slot.buffer.unmap();
                if end >= start {
                    self.samples_ms
                        .push((end - start) as f64 * self.timestamp_period / 1_000_000.0);
                }
            }
            slot.busy = false;
        }
    }

    pub fn finish(mut self, device: &wgpu::Device) -> Result<Vec<f64>, wgpu::PollError> {
        device.poll(wgpu::PollType::wait_indefinitely())?;
        self.collect();
        Ok(self.samples_ms)
    }
}
