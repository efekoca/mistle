//! Vectors, turns and cameras, as the rig has them.

pub(super) type V3 = [f32; 3];
pub(super) type Quat = [f32; 4];
pub(super) type Rows = [[f32; 4]; 3];

pub(super) fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
pub(super) fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(super) fn times(a: V3, k: f32) -> V3 {
    a.map(|n| n * k)
}
pub(super) fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(super) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(super) fn unit(a: V3) -> V3 {
    times(a, 1. / dot(a, a).sqrt().max(1e-9))
}
pub(super) fn wide([x, y, z]: V3, w: f32) -> [f32; 4] {
    [x, y, z, w]
}
pub(super) fn turn([x, y, z, w]: Quat, v: V3) -> V3 {
    let u = [x, y, z];
    let t = add(cross(u, v), times(v, w));
    add(v, times(cross(u, t), 2.))
}
pub(super) fn back([x, y, z, w]: Quat) -> Quat {
    [-x, -y, -z, w]
}
pub(super) fn both([ax, ay, az, aw]: Quat, [bx, by, bz, bw]: Quat) -> Quat {
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}
/// Where something is, how it is turned and how large it is along its own axes.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub at: V3,
    pub turn: Quat,
    pub size: V3,
}

impl Place {
    pub fn on(self, [x, y, z]: V3, turned: Quat, size: V3) -> Self {
        let [a, b, c] = self.size;
        Self {
            at: add(self.at, turn(self.turn, [x * a, y * b, z * c])),
            turn: both(self.turn, turned),
            // Only a bone carries another thing, and it is as large each way.
            size: times(size, a),
        }
    }

    fn axes(self) -> [V3; 3] {
        [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|axis| turn(self.turn, axis))
    }

    /// Rows that take a point to the world from `z` in front of the bone.
    pub fn rows(self, z: f32) -> Rows {
        let [x, y, w] = self.axes();
        let [a, b, c] = self.size;
        std::array::from_fn(|i| [x[i] * a, y[i] * b, w[i] * c, self.at[i] - w[i] * c * z])
    }

    pub fn turns(self) -> Rows {
        let [x, y, w] = self.axes();
        // The flake has no size left once it has melted.
        let [a, b, c] = self.size.map(|s| s.max(1e-6));
        std::array::from_fn(|i| [x[i] / a, y[i] / b, w[i] / c, 0.])
    }

    /// Columns that take a point in the world back onto it.
    pub fn inverse(self) -> [[f32; 4]; 4] {
        let axes = self.axes();
        let row = |i: usize| {
            wide(
                times(axes[i], 1. / self.size[i]),
                -dot(axes[i], self.at) / self.size[i],
            )
        };
        let rows = [row(0), row(1), row(2), [0., 0., 0., 1.]];
        std::array::from_fn(|c| std::array::from_fn(|r| rows[r][c]))
    }
}

/// A camera that sees everything as large, however far it is.
pub(super) struct Eye {
    at: V3,
    axes: [V3; 3],
}

impl Eye {
    pub fn new(at: V3, target: V3) -> Self {
        let z = unit(sub(at, target));
        let x = unit(cross([0., 1., 0.], z));
        Self {
            at,
            axes: [x, cross(z, x), z],
        }
    }

    pub fn at(&self) -> V3 {
        self.at
    }

    pub fn view(&self) -> [[f32; 4]; 4] {
        let rows = [0, 1, 2].map(|i| wide(self.axes[i], -dot(self.axes[i], self.at)));
        std::array::from_fn(|c| {
            std::array::from_fn(|r| if r < 3 { rows[r][c] } else { f32::from(c == 3) })
        })
    }

    /// The box `[left, right, bottom, top, near, far]` to -1..1 (or 0..1) across and 0..1 in depth.
    pub fn frame(
        &self,
        [left, right, bottom, top, near, far]: [f32; 6],
        from: f32,
    ) -> [[f32; 4]; 4] {
        let view = self.view();
        let size = [right - left, top - bottom, far - near];
        let span = 1. - from;
        let scale = [span / size[0], span / size[1], -1. / size[2]];
        let shift = [
            from - left * scale[0],
            from - bottom * scale[1],
            -near / size[2],
        ];
        view.map(|c| {
            [
                c[0] * scale[0] + shift[0] * c[3],
                c[1] * scale[1] + shift[1] * c[3],
                c[2] * scale[2] + shift[2] * c[3],
                c[3],
            ]
        })
    }

    pub fn sees(&self, v: V3) -> V3 {
        self.axes.map(|axis| dot(axis, v))
    }
}
