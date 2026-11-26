// Port of TBox3D from src/transform/castleboxes.pas.
// Original implementation copyright 2003–2023 Michalis Kamburelis.
// See COPYING.md at the repository root.

use glam::Vec3;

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
