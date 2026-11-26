use bytemuck::{Pod, Zeroable};
use castle_rust::bounds::{Bounds, Frustum};
use glam::{Mat4, Vec3};

pub const CUBE_HALF_SIZE: f32 = 0.75;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    position_and_scale: [f32; 4],
}

impl Instance {
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &wgpu::vertex_attr_array![2 => Float32x4],
    };

    pub fn grid(count: u32) -> Vec<Self> {
        let width = (count as f32).sqrt().ceil() as u32;
        let height = count.div_ceil(width);
        let spacing = 0.33;
        let scale = if count == 1 { 1.0 } else { 0.18 };
        (0..count)
            .map(|index| Self {
                position_and_scale: [
                    (index.rem_euclid(width) as f32 - (width - 1) as f32 * 0.5) * spacing,
                    0.0,
                    ((index / width) as f32 - (height - 1) as f32 * 0.5) * spacing,
                    scale,
                ],
            })
            .collect()
    }

    fn bounds(self) -> Bounds {
        let [x, y, z, scale] = self.position_and_scale;
        let center = Vec3::new(x, y, z);
        let half_size = scale * CUBE_HALF_SIZE;
        // The square base can rotate through any angle around Y.
        let radius = half_size * std::f32::consts::SQRT_2;
        let extent = Vec3::new(radius, half_size, radius);
        Bounds {
            min: center - extent,
            max: center + extent,
        }
    }

    fn depth(self, view_depth_axis: Vec3) -> f32 {
        let [x, y, z, _] = self.position_and_scale;
        Vec3::new(x, y, z).dot(view_depth_axis)
    }
}

pub fn visible_instances(
    instances: &[Instance],
    view_projection: Mat4,
    view: Mat4,
) -> Vec<Instance> {
    let frustum = Frustum::from_view_projection(view_projection);
    let mut visible: Vec<_> = instances
        .iter()
        .copied()
        .filter(|instance| frustum.intersects(instance.bounds()))
        .collect();
    // Nearer geometry writes depth first, so the GPU can skip more occluded fragments.
    let view_depth_axis = -view.row(2).truncate();
    visible.sort_unstable_by(|a, b| {
        a.depth(view_depth_axis)
            .total_cmp(&b.depth(view_depth_axis))
    });
    visible
}
