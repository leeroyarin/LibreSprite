// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::Rgba;

/// One of the six orthographic views of a Six Surface model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Face {
    Top,
    Down,
    Front,
    Back,
    Right,
    Left,
}

/// Model axis in index space: X grows right, Y grows down and Z grows toward the front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// Face pixel coordinate: u runs right and v runs down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UvCoord {
    U,
    V,
}

/// How one face coordinate maps to a model axis. A flipped axis runs against the face coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaceAxis {
    pub axis: Axis,
    pub along: UvCoord,
    pub flipped: bool,
}

/// Default preview camera for a face, in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CameraPreset {
    pub yaw: i32,
    pub pitch: i32,
}

struct Spec {
    slice_name: &'static str,
    display_name: &'static str,
    grid: (usize, usize),
    color: [u8; 3],
    camera: CameraPreset,
    axes: [FaceAxis; 2],
}

const fn axis(axis: Axis, along: UvCoord, flipped: bool) -> FaceAxis {
    FaceAxis {
        axis,
        along,
        flipped,
    }
}

const fn camera(yaw: i32, pitch: i32) -> CameraPreset {
    CameraPreset { yaw, pitch }
}

const SPECS: [Spec; 6] = [
    Spec {
        slice_name: "TOP",
        display_name: "Top",
        grid: (0, 0),
        color: [168, 85, 247],
        camera: camera(45, 60),
        axes: [
            axis(Axis::X, UvCoord::U, false),
            axis(Axis::Z, UvCoord::V, false),
        ],
    },
    Spec {
        slice_name: "DOWN",
        display_name: "Bottom",
        grid: (0, 1),
        color: [244, 63, 94],
        camera: camera(45, -60),
        axes: [
            axis(Axis::X, UvCoord::U, false),
            axis(Axis::Z, UvCoord::V, true),
        ],
    },
    Spec {
        slice_name: "FRONT",
        display_name: "Front",
        grid: (1, 0),
        color: [0, 229, 255],
        camera: camera(0, 0),
        axes: [
            axis(Axis::X, UvCoord::U, false),
            axis(Axis::Y, UvCoord::V, false),
        ],
    },
    Spec {
        slice_name: "BACK",
        display_name: "Back",
        grid: (1, 1),
        color: [59, 130, 246],
        camera: camera(180, 0),
        axes: [
            axis(Axis::X, UvCoord::U, true),
            axis(Axis::Y, UvCoord::V, false),
        ],
    },
    Spec {
        slice_name: "RIGHT",
        display_name: "Right",
        grid: (2, 0),
        color: [245, 158, 11],
        camera: camera(-90, 0),
        axes: [
            axis(Axis::Z, UvCoord::U, true),
            axis(Axis::Y, UvCoord::V, false),
        ],
    },
    Spec {
        slice_name: "LEFT",
        display_name: "Left",
        grid: (2, 1),
        color: [16, 185, 129],
        camera: camera(90, 0),
        axes: [
            axis(Axis::Z, UvCoord::U, false),
            axis(Axis::Y, UvCoord::V, false),
        ],
    },
];

impl Face {
    /// Faces in table order: Top, Down, Front, Back, Right, Left.
    pub const ALL: [Face; 6] = [
        Face::Top,
        Face::Down,
        Face::Front,
        Face::Back,
        Face::Right,
        Face::Left,
    ];

    /// Position in [`Face::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }

    fn spec(self) -> &'static Spec {
        &SPECS[self.index()]
    }

    /// Slice name that marks this face on the sheet, such as `TOP`.
    pub fn slice_name(self) -> &'static str {
        self.spec().slice_name
    }

    /// Name shown in the studio, such as `Bottom` for [`Face::Down`].
    pub fn display_name(self) -> &'static str {
        self.spec().display_name
    }

    /// Column and row of this face in the 3×2 sheet grid.
    pub fn grid(self) -> (usize, usize) {
        self.spec().grid
    }

    /// Panel and slice colour, opaque.
    pub fn color(self) -> Rgba {
        let [r, g, b] = self.spec().color;
        [r, g, b, 255]
    }

    pub fn camera(self) -> CameraPreset {
        self.spec().camera
    }

    /// The face on the other side of the model.
    pub const fn opposite(self) -> Face {
        match self {
            Face::Top => Face::Down,
            Face::Down => Face::Top,
            Face::Front => Face::Back,
            Face::Back => Face::Front,
            Face::Right => Face::Left,
            Face::Left => Face::Right,
        }
    }

    /// The u mapping, then the v mapping.
    pub fn axes(self) -> [FaceAxis; 2] {
        self.spec().axes
    }

    /// The model axis this face looks along.
    pub fn depth_axis(self) -> Axis {
        match self.axes().map(|a| a.axis) {
            [Axis::X, Axis::Z] | [Axis::Z, Axis::X] => Axis::Y,
            [Axis::X, Axis::Y] | [Axis::Y, Axis::X] => Axis::Z,
            _ => Axis::X,
        }
    }

    /// Model cell indices `[x, y, z]` that face pixel `(u, v)` covers on a face of `w` × `h` pixels.
    /// The depth axis is `None`. A flipped axis counts from the far edge.
    pub fn model_cell(self, u: u32, v: u32, w: u32, h: u32) -> [Option<u32>; 3] {
        let mut cell = [None; 3];
        for map in self.axes() {
            let (value, extent) = match map.along {
                UvCoord::U => (u, w),
                UvCoord::V => (v, h),
            };
            let value = if map.flipped {
                extent.saturating_sub(1).saturating_sub(value)
            } else {
                value
            };
            cell[map.axis as usize] = Some(value);
        }
        cell
    }

    /// Matches a slice or layer name to a face. Case is ignored, one `surface_` or `face_` prefix is
    /// stripped, and `bottom` is accepted for [`Face::Down`].
    pub fn from_name(name: &str) -> Option<Face> {
        let lower = name.to_ascii_lowercase();
        let base = lower
            .strip_prefix("surface_")
            .or_else(|| lower.strip_prefix("face_"))
            .unwrap_or(&lower);
        match base {
            "top" => Some(Face::Top),
            "down" | "bottom" => Some(Face::Down),
            "front" => Some(Face::Front),
            "back" => Some(Face::Back),
            "right" => Some(Face::Right),
            "left" => Some(Face::Left),
            _ => None,
        }
    }
}
