use crate::{geometry::Vector, polymesh::PolyMesh};
use isogaze_verify::{Conditions, Covered, Parameter};

pub(crate) struct Enclosure {
    lower: Vector,
    upper: Vector,
}

impl Enclosure {
    pub(crate) fn of(mesh: &PolyMesh) -> Option<Self> {
        let mut bounds = Self {
            lower: [f64::INFINITY; 3],
            upper: [f64::NEG_INFINITY; 3],
        };
        for point in mesh.points() {
            for (axis, &value) in point.iter().enumerate() {
                bounds.lower[axis] = bounds.lower[axis].min(value);
                bounds.upper[axis] = bounds.upper[axis].max(value);
            }
        }
        (mesh
            .patches
            .iter()
            .flat_map(|patch| patch.faces.clone())
            .all(|face| bounds.plane(mesh, face).is_some()))
        .then_some(bounds)
    }

    pub(crate) fn plane(&self, mesh: &PolyMesh, face: usize) -> Option<(usize, usize)> {
        (0..3).find_map(|axis| {
            [self.lower[axis], self.upper[axis]]
                .into_iter()
                .position(|coordinate| {
                    mesh.face_corners(face).iter().all(|&node| {
                        (mesh.points()[node][axis] - coordinate).abs() <= 1e-9 * self.span(axis)
                    })
                })
                .map(|side| (axis, side))
        })
    }

    pub(crate) fn span(&self, axis: usize) -> f64 {
        self.upper[axis] - self.lower[axis]
    }

    pub(crate) fn one_layer(&self, mesh: &PolyMesh, axis: usize) -> bool {
        mesh.points().iter().all(|point| {
            (point[axis] - self.lower[axis]).abs() <= 1e-9 * self.span(axis)
                || (point[axis] - self.upper[axis]).abs() <= 1e-9 * self.span(axis)
        })
    }
}

pub(crate) fn range<const N: usize>(setting: &str, values: [(&str, f64); N]) -> Conditions {
    Conditions {
        setting: [("geometry".into(), setting.into())].into(),
        parameters: values
            .map(|(name, value)| (name.into(), Parameter::new(value, "1", Covered::Between)))
            .into(),
        ..Conditions::default()
    }
}

pub(crate) fn separate(reason: &str) -> Conditions {
    Conditions {
        not_comparable: Some(reason.into()),
        ..Conditions::default()
    }
}
