use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Pose {
    pub x_mm: f64,
    pub y_mm: f64,
    pub z_mm: f64,
    pub rotation_deg: f64,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize)]
pub enum Side {
    #[default]
    Top,
    Bottom,
}

impl Side {
    pub(crate) fn compose(self, local: Self) -> Self {
        if self == local {
            Self::Top
        } else {
            Self::Bottom
        }
    }
}

/// Rigid XY transform with optional horizontal reflection and an independent Z offset.
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    x_axis: [f64; 2],
    y_axis: [f64; 2],
    origin: [f64; 3],
    pub side: Side,
}

impl Frame {
    pub const IDENTITY: Self = Self {
        x_axis: [1.0, 0.0],
        y_axis: [0.0, 1.0],
        origin: [0.0; 3],
        side: Side::Top,
    };

    pub fn child(self, pose: Pose, side: Side, width_mm: f64) -> Self {
        let (sin, cos) = pose.rotation_deg.to_radians().sin_cos();
        let (x_axis, shift) = match side {
            Side::Top => ([cos, sin], 0.0),
            Side::Bottom => ([-cos, -sin], width_mm),
        };
        let [x, y] = self.point(pose.x_mm + shift * cos, pose.y_mm + shift * sin);
        Self {
            x_axis: self.vector(x_axis[0], x_axis[1]),
            y_axis: self.vector(-sin, cos),
            origin: [x, y, self.origin[2] + pose.z_mm],
            side: self.side.compose(side),
        }
    }

    pub fn placement(self, pose: Pose) -> Pose {
        let [x_mm, y_mm] = self.point(pose.x_mm, pose.y_mm);
        // OpenPnP reports the transform angle without its X reflection and adds
        // the stored placement angle, including for placements on the bottom.
        let sign = if self.side == Side::Top { 1.0 } else { -1.0 };
        let angle = (sign * self.x_axis[1]).atan2(sign * self.x_axis[0]);
        Pose {
            x_mm,
            y_mm,
            z_mm: self.origin[2] + pose.z_mm,
            rotation_deg: angle.to_degrees() + pose.rotation_deg,
        }
    }

    fn vector(self, x: f64, y: f64) -> [f64; 2] {
        [
            self.x_axis[0] * x + self.y_axis[0] * y,
            self.x_axis[1] * x + self.y_axis[1] * y,
        ]
    }

    pub(crate) fn point(self, x: f64, y: f64) -> [f64; 2] {
        let [x, y] = self.vector(x, y);
        [self.origin[0] + x, self.origin[1] + y]
    }
}
