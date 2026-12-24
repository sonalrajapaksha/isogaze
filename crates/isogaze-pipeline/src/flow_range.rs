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

    pub(crate) fn wall_cells(&self, mesh: &PolyMesh, axis: usize) -> f64 {
        let centres = mesh.cell_centres();
        let width = mesh
            .patches
            .iter()
            .flat_map(|patch| patch.faces.clone())
            .filter_map(|face| {
                let (normal, side) = self.plane(mesh, face)?;
                let (owner, _) = mesh.face_cells(face);
                let wall = [self.lower[axis], self.upper[axis]][side];
                (normal == axis).then(|| 2. * (centres[owner][axis] - wall).abs())
            })
            .fold(0., f64::max);
        self.span(axis) / width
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

pub(crate) fn resolved(mut conditions: Conditions, cells: f64) -> Conditions {
    conditions.parameters.insert(
        "effective_wall_cells".into(),
        Parameter::new(cells, "1", Covered::AtLeastSmallest),
    );
    conditions
}

pub(crate) fn resolution_check(
    conditions: Conditions,
    accuracy: f64,
) -> Result<isogaze_verify::ReportCheck, isogaze_verify::ReportError> {
    use isogaze_verify::{CheckOutcome, ReportCheck, Verdict};
    let outcome = if let Some(parameter) = conditions.parameters.get("effective_wall_cells") {
        let cells = parameter.value;
        let (coefficient, target) = if conditions.parameters.contains_key("rayleigh_number") {
            (1., "both isothermal walls of the cavity")
        } else {
            (4.3, "both transverse directions of the duct")
        };
        let error = coefficient / cells.powi(2);
        let required = (coefficient / accuracy).sqrt();
        CheckOutcome {
            verdict: if error > accuracy {
                Verdict::Warn
            } else {
                Verdict::Pass
            },
            reason: if error > accuracy {
                format!(
                    "Estimated mesh error {:.2}% exceeds {:.2}%. Refine at {target} to at least {required:.2} effective wall cells and repeat the mesh study.",
                    error * 100.,
                    accuracy * 100.
                )
            } else {
                format!(
                    "Estimated wall discretization error {:.2}% is within {:.2}%.",
                    error * 100.,
                    accuracy * 100.
                )
            },
            evidence: vec![
                isogaze_verify::Evidence {
                    quantity: "effective_wall_cells".into(),
                    unit: "1".into(),
                    value: Some(cells),
                },
                isogaze_verify::Evidence {
                    quantity: "estimated_relative_error".into(),
                    unit: "1".into(),
                    value: Some(error),
                },
            ],
        }
    } else {
        CheckOutcome { verdict:Verdict::NotApplicable, reason:"The mesh studies cover developed rectangular ducts and two-dimensional opposing isothermal walls. Verify this geometry by mesh refinement.".into(), evidence:vec![] }
    };
    ReportCheck::new(
        "flow.mesh-resolution",
        1,
        "Compare the second-order wall spacing error estimate with the requested relative accuracy.",
        accuracy,
        outcome,
    )
}
