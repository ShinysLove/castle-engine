// Port of TBox3D from src/transform/castleboxes.pas.
// Original implementation copyright 2003–2023 Michalis Kamburelis.
// See COPYING.md at the repository root.

use glam::{Mat4, Vec3, Vec4};

/// An axis-aligned box. As in Castle, its corners are stored in min-max order.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub const EMPTY: Self = Self {
        min: Vec3::ZERO,
        max: Vec3::NEG_ONE,
    };

    pub fn is_empty(self) -> bool {
        self.min.x > self.max.x
    }

    pub fn contains(self, point: Vec3) -> bool {
        !self.is_empty() && self.min.cmple(point).all() && point.cmple(self.max).all()
    }

    /// Boxes that touch along a face, edge, or point also collide.
    pub fn collides(self, other: Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && !self.max.cmplt(other.min).any()
            && !other.max.cmplt(self.min).any()
    }
}

/// The six inward-facing planes of the camera's clip volume.
pub struct Frustum([Vec4; 6]);

impl Frustum {
    pub fn from_view_projection(view_projection: Mat4) -> Self {
        let [x, y, z, w] = view_projection
            .transpose()
            .to_cols_array_2d()
            .map(Vec4::from_array);
        // WebGPU clips Z to [0, w] and X/Y to [-w, w].
        Self([w + x, w - x, w + y, w - y, z, w - z])
    }

    /// Conservatively keeps boxes that touch or cross any camera plane.
    pub fn intersects(&self, bounds: Bounds) -> bool {
        !bounds.is_empty()
            && self.0.iter().all(|plane| {
                let normal = plane.truncate();
                let farthest = (normal * bounds.min).max(normal * bounds.max);
                farthest.element_sum() + plane.w >= -1.0e-5
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frustum_uses_webgpu_clip_planes() {
        let frustum = Frustum::from_view_projection(Mat4::IDENTITY);
        let point = |x, y, z| {
            let point = Vec3::new(x, y, z);
            Bounds {
                min: point,
                max: point,
            }
        };
        assert!(frustum.intersects(point(0.0, 0.0, 0.5)));
        assert!(frustum.intersects(point(1.0, -1.0, 0.0)));
        assert!(frustum.intersects(point(0.0, 0.0, 1.0)));
        assert!(!frustum.intersects(Bounds::EMPTY));
        for [x, y, z] in [
            [-1.1, 0.0, 0.5],
            [1.1, 0.0, 0.5],
            [0.0, -1.1, 0.5],
            [0.0, 1.1, 0.5],
            [0.0, 0.0, -0.1],
            [0.0, 0.0, 1.1],
        ] {
            assert!(!frustum.intersects(point(x, y, z)));
        }
        assert!(frustum.intersects(Bounds {
            min: Vec3::new(-1.2, -0.5, -0.1),
            max: Vec3::new(0.5, 0.5, 0.5),
        }));
    }

    #[test]
    fn perspective_frustum_rejects_boxes_behind_the_camera() {
        let view = Mat4::look_at_rh(Vec3::Z * 3.0, Vec3::ZERO, Vec3::Y);
        let projection = Mat4::perspective_rh(60.0_f32.to_radians(), 1.0, 0.1, 10.0);
        let frustum = Frustum::from_view_projection(projection * view);
        assert!(frustum.intersects(Bounds {
            min: -Vec3::ONE,
            max: Vec3::ONE
        }));
        assert!(!frustum.intersects(Bounds {
            min: Vec3::new(-0.1, -0.1, 4.0),
            max: Vec3::new(0.1, 0.1, 5.0),
        }));
    }
}
