use std::{error::Error, sync::Arc, time::Instant};

use bytemuck::{Pod, Zeroable};
use castle_rust::bounds::Bounds;
use glam::{Mat4, Vec3};
use wgpu::{CurrentSurfaceTexture, util::DeviceExt};
use winit::{dpi::PhysicalSize, event_loop::OwnedDisplayHandle, window::Window};

use super::{
    Options,
    profiling::{CpuTiming, GpuProfiler},
    scene::{CUBE_HALF_SIZE, Instance, visible_instances},
};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
const ROTATION_OFFSET: wgpu::BufferAddress =
    std::mem::offset_of!(SceneUniforms, rotation) as wgpu::BufferAddress;

#[repr(C, align(16))]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SceneUniforms {
    view_projection: [[f32; 4]; 4],
    rotation: [f32; 2],
    padding: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
}

pub struct Frame {
    pub shown_at: Option<Instant>,
    pub redraw: bool,
    pub cpu_timing: Option<CpuTiming>,
}

pub struct Renderer {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    instance_buffer: wgpu::Buffer,
    instances: Vec<Instance>,
    visible_count: u32,
    batched: bool,
    culling: bool,
    require_immediate: bool,
    view_projection: Option<Mat4>,
    gpu_timing: Option<GpuProfiler>,
    depth: Option<wgpu::TextureView>,
    started: Instant,
    adapter_name: String,
}

impl Renderer {
    pub async fn new(
        display: OwnedDisplayHandle,
        window: Arc<Window>,
        options: &Options,
    ) -> Result<Self, Box<dyn Error>> {
        let instance = wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(display)),
        );
        let surface = instance.create_surface(window.clone())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                power_preference: wgpu::PowerPreference::LowPower,
                ..Default::default()
            })
            .await?;
        let info = adapter.get_info();
        let adapter_name = format!("{} ({:?})", info.name, info.backend);
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("GPU cannot render to the window surface")?;
        let capabilities = surface.get_capabilities(&adapter);
        if let Some(format) = capabilities
            .formats
            .into_iter()
            .find(wgpu::TextureFormat::is_srgb)
        {
            config.format = format;
        }
        if options.no_vsync {
            if !capabilities
                .present_modes
                .contains(&wgpu::PresentMode::Immediate)
            {
                return Err(
                    "the current GPU surface does not support --no-vsync (Immediate mode)".into(),
                );
            }
            config.present_mode = wgpu::PresentMode::Immediate;
        } else if options.benchmark.is_some() {
            config.present_mode = wgpu::PresentMode::Fifo;
            for mode in [wgpu::PresentMode::Immediate, wgpu::PresentMode::Mailbox] {
                if capabilities.present_modes.contains(&mode) {
                    config.present_mode = mode;
                    break;
                }
            }
        }
        let timestamp_feature = wgpu::Features::TIMESTAMP_QUERY;
        let profile_gpu =
            options.benchmark.is_some() && adapter.features().contains(timestamp_feature);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: if profile_gpu {
                    timestamp_feature
                } else {
                    wgpu::Features::empty()
                },
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cube shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Opaque mesh pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[
                    wgpu::VertexBufferLayout {
                        array_stride: size_of::<Vertex>() as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                    },
                    Instance::LAYOUT,
                ],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(config.format.into())],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Camera and rotation uniforms"),
            size: size_of::<SceneUniforms>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Scene bindings"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let (cube_vertices, cube_indices) = box_geometry(Bounds {
            min: Vec3::splat(-CUBE_HALF_SIZE),
            max: Vec3::splat(CUBE_HALF_SIZE),
        });
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cube vertices"),
            contents: bytemuck::cast_slice(&cube_vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cube indices"),
            contents: bytemuck::cast_slice(&cube_indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let instances = Instance::grid(options.instances);
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Visible cube instances"),
            size: (instances.len() * size_of::<Instance>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !options.culling {
            queue.write_buffer(&instance_buffer, 0, bytemuck::cast_slice(&instances));
        }
        let gpu_timing = profile_gpu.then(|| GpuProfiler::new(&device, &queue));
        let mut renderer = Self {
            instance,
            adapter,
            surface,
            config,
            device,
            queue,
            pipeline,
            uniforms,
            bind_group,
            vertices,
            indices,
            index_count: cube_indices.len() as u32,
            instance_buffer,
            instances,
            visible_count: options.instances,
            batched: options.batched,
            culling: options.culling,
            require_immediate: options.no_vsync,
            view_projection: None,
            gpu_timing,
            depth: None,
            started: Instant::now(),
            adapter_name,
        };
        renderer.resize(size);
        Ok(renderer)
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn vsync_is_disabled(&self) -> bool {
        self.config.present_mode == wgpu::PresentMode::Immediate
    }

    pub fn print_benchmark_scene(&self) {
        let draw_calls = if self.batched {
            u32::from(self.visible_count > 0)
        } else {
            self.visible_count
        };
        println!(
            "{}; {}x{}; {:?}; {} / {} instances; {} draw calls",
            self.adapter_name,
            self.config.width,
            self.config.height,
            self.config.present_mode,
            self.visible_count,
            self.instances.len(),
            draw_calls,
        );
    }

    pub fn finish_gpu_timing(&mut self) -> Result<Option<Vec<f64>>, wgpu::PollError> {
        self.gpu_timing
            .take()
            .map(|profile| profile.finish(&self.device))
            .transpose()
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            self.depth = None;
            return;
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Scene depth"),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        self.depth = Some(depth.create_view(&Default::default()));

        let aspect = size.width as f32 / size.height as f32;
        let projection = Mat4::perspective_rh(50.0_f32.to_radians(), aspect, 0.1, 50.0);
        let view = Mat4::look_at_rh(Vec3::new(2.7, 1.9, 3.8), Vec3::ZERO, Vec3::Y);
        let view_projection = projection * view;
        // Only the camera or viewport can change visibility. The bounds enclose every rotation.
        if self.view_projection != Some(view_projection) {
            self.view_projection = Some(view_projection);
            self.queue.write_buffer(
                &self.uniforms,
                0,
                bytemuck::bytes_of(&view_projection.to_cols_array_2d()),
            );
            if self.culling {
                let visible = visible_instances(&self.instances, view_projection, view);
                if !visible.is_empty() {
                    self.queue.write_buffer(
                        &self.instance_buffer,
                        0,
                        bytemuck::cast_slice(&visible),
                    );
                }
                self.visible_count = visible.len() as u32;
            }
        }
    }

    pub fn draw(
        &mut self,
        window: &Arc<Window>,
        measurement_frame: Option<usize>,
    ) -> Result<Frame, Box<dyn Error>> {
        let waiting = Frame {
            shown_at: None,
            redraw: false,
            cpu_timing: None,
        };
        let retrying = Frame {
            redraw: true,
            ..waiting
        };
        let Some(depth) = &self.depth else {
            return Ok(waiting);
        };
        let acquire_start = measurement_frame.map(|_| Instant::now());
        let (frame, suboptimal) = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => (frame, false),
            CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            CurrentSurfaceTexture::Timeout => return Ok(retrying),
            CurrentSurfaceTexture::Occluded => return Ok(waiting),
            CurrentSurfaceTexture::Outdated => {
                self.resize(window.inner_size());
                return Ok(retrying);
            }
            CurrentSurfaceTexture::Lost => {
                let surface = self.instance.create_surface(window.clone())?;
                let capabilities = surface.get_capabilities(&self.adapter);
                if !capabilities.formats.contains(&self.config.format) {
                    return Err(
                        "recreated window surface does not support the pipeline format".into(),
                    );
                }
                if !capabilities
                    .present_modes
                    .contains(&self.config.present_mode)
                {
                    if self.require_immediate {
                        return Err("the recreated GPU surface does not support --no-vsync".into());
                    }
                    self.config.present_mode = wgpu::PresentMode::Fifo;
                }
                self.surface = surface;
                self.resize(window.inner_size());
                return Ok(retrying);
            }
            CurrentSurfaceTexture::Validation => {
                return Err("window surface validation failed".into());
            }
        };
        let acquired = acquire_start.map(|start| start.elapsed());
        let gpu_slot = self
            .gpu_timing
            .as_mut()
            .zip(measurement_frame)
            .and_then(|(gpu, index)| gpu.sample_slot(&self.device, index));
        let encode_start = measurement_frame.map(|_| Instant::now());
        let angle = self.started.elapsed().as_secs_f32();
        let (sine, cosine) = angle.sin_cos();
        let rotation = [sine, cosine];
        self.queue.write_buffer(
            &self.uniforms,
            ROTATION_OFFSET,
            bytemuck::bytes_of(&rotation),
        );

        let color = frame.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Draw scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.025,
                            g: 0.034,
                            b: 0.05,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self
                    .gpu_timing
                    .as_ref()
                    .zip(gpu_slot)
                    .map(|(gpu, _)| gpu.timestamp_writes()),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
            if self.batched {
                if self.visible_count > 0 {
                    pass.draw_indexed(0..self.index_count, 0, 0..self.visible_count);
                }
            } else {
                for instance in 0..self.visible_count {
                    pass.draw_indexed(0..self.index_count, 0, instance..instance + 1);
                }
            }
        }
        if let Some((gpu, index)) = self.gpu_timing.as_mut().zip(gpu_slot) {
            gpu.read_after_submit(&mut encoder, index);
        }
        self.queue.submit([encoder.finish()]);
        let cpu_timing = acquired
            .zip(encode_start)
            .map(|(acquire, start)| CpuTiming {
                acquire,
                encode: start.elapsed(),
            });
        window.pre_present_notify();
        frame.present();
        let shown_at = Instant::now();
        if suboptimal {
            self.resize(window.inner_size());
        }
        Ok(Frame {
            shown_at: Some(shown_at),
            redraw: true,
            cpu_timing,
        })
    }
}

fn box_geometry(bounds: Bounds) -> (Vec<Vertex>, Vec<u16>) {
    let min = bounds.min;
    let max = bounds.max;
    let points = [
        [min.x, min.y, min.z],
        [max.x, min.y, min.z],
        [max.x, max.y, min.z],
        [min.x, max.y, min.z],
        [min.x, min.y, max.z],
        [max.x, min.y, max.z],
        [max.x, max.y, max.z],
        [min.x, max.y, max.z],
    ];
    let faces = [
        ([1, 0, 3, 2], Vec3::NEG_Z),
        ([4, 5, 6, 7], Vec3::Z),
        ([0, 4, 7, 3], Vec3::NEG_X),
        ([5, 1, 2, 6], Vec3::X),
        ([3, 7, 6, 2], Vec3::Y),
        ([0, 1, 5, 4], Vec3::NEG_Y),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (face, normal) in faces {
        let base = vertices.len() as u16;
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        for index in face {
            vertices.push(Vertex {
                position: points[index],
                normal: normal.to_array(),
            });
        }
    }
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_box_preserves_outward_triangle_winding() {
        let (vertices, indices) = box_geometry(Bounds {
            min: -Vec3::ONE,
            max: Vec3::ONE,
        });
        assert_eq!(vertices.len(), 24);
        assert_eq!(indices.len(), 36);
        for &[a, b, c] in indices.as_chunks::<3>().0 {
            let a = vertices[usize::from(a)];
            let b = vertices[usize::from(b)];
            let c = vertices[usize::from(c)];
            assert_eq!(a.normal, b.normal);
            assert_eq!(a.normal, c.normal);
            let origin = Vec3::from_array(a.position);
            let ab = Vec3::from_array(b.position) - origin;
            let ac = Vec3::from_array(c.position) - origin;
            let normal = Vec3::from_array(a.normal);
            assert!(ab.cross(ac).dot(normal) > 0.0);
            assert!(origin.dot(normal) > 0.0);
        }
    }
}
