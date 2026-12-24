use crate::{SolveError, calculix, geometry::Vector, solid::Elements, solved_dataset};

const MODE_SHAPE_VALUE_BYTES: u64 = 19;
const PRINTED_VALUE_BYTES: u64 = 10;
const ZERO_BYTES: u64 = "0.0,".len() as u64;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StoredFields {
    pub(crate) mode_shapes: u32,
    pub(crate) movements: u32,
    pub(crate) values_per_point: u32,
}

impl StoredFields {
    fn bytes(self, points: u64, held: u64) -> u64 {
        let movement = |value_bytes| (3 * points - held) * value_bytes + held * ZERO_BYTES;
        u64::from(self.mode_shapes) * movement(MODE_SHAPE_VALUE_BYTES)
            + u64::from(self.movements) * movement(PRINTED_VALUE_BYTES)
            + u64::from(self.values_per_point) * points * PRINTED_VALUE_BYTES
    }
}

pub(crate) fn require_room<'a>(
    points: &[Vector],
    elements: &Elements,
    held: impl Iterator<Item = &'a [bool; 3]>,
    fields: StoredFields,
    limit: u64,
) -> Result<(), SolveError> {
    let held = held.flatten().filter(|&&held| held).count() as u64;
    let bytes = solved_dataset::stored_mesh_bytes(points, &calculix::result_cells(elements))?
        + fields.bytes(points.len() as u64, held);
    if bytes > limit {
        return Err(SolveError::Budget(format!(
            "the result would need about {} MiB, and one file may have {} MiB, so the case was not solved. Use larger cells or ask for fewer modes",
            bytes.div_ceil(1 << 20),
            limit >> 20
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CaseDocument, PreparedCase, SolvedDataset, Solver, prepared::Setup, solid_analysis::modes,
        solid_analysis::results, solid_mesh::SolidMesh,
    };
    use serde_json::{Value, json};
    use std::path::PathBuf;

    fn mesh(folder: &std::path::Path, length: u32) -> PathBuf {
        let path = folder.join("mesh.json");
        let mesh = json!({"version": 1, "block": {
            "origin_m": [0.0, 0.0, 0.0], "size_m": [0.2, 0.02, 0.03], "divisions": [length, 5],
            "layers": [{"name": "body", "divisions": 5}], "element": "hexahedron20",
            "faces": {"x_min": "root", "x_max": "tip"}
        }});
        std::fs::write(&path, mesh.to_string()).unwrap();
        path
    }

    fn case(step: Value, output: Value) -> CaseDocument {
        let case = json!({
            "version": 3, "intent": "Measure the size of a result.",
            "materials": [{"name": "steel", "density_kg_m3": 7850.0,
                "elastic": {"young_modulus_pa": 2e11, "poisson_ratio": 0.3}}],
            "bodies": [{"name": "bar", "regions": ["body"], "material": "steel"}],
            "steps": [step], "outputs": [output]
        });
        CaseDocument::parse(case.to_string().as_bytes()).unwrap()
    }

    fn frequency(modes: u32) -> CaseDocument {
        case(
            json!({"name": "modes", "analysis": "frequency", "modes": modes, "conditions": [
                {"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]},
                {"region": "tip", "condition": "free"}
            ]}),
            json!({"name": "first", "quantity": "natural_frequency", "mode": 1, "relative_accuracy": 0.02}),
        )
    }

    fn check(document: CaseDocument, length: u32) -> Result<(), SolveError> {
        let folder = tempfile::tempdir().unwrap();
        let mesh = mesh(folder.path(), length);
        PreparedCase::new(document, Some(&mesh), &Default::default())
            .unwrap()
            .require_storable_result(Solver::Calculix)
    }

    #[test]
    fn a_solve_whose_result_cannot_be_stored_is_refused_before_it_starts() {
        check(frequency(200), 40).unwrap();
        check(frequency(20), 48).unwrap();
        let error = check(frequency(200), 48).unwrap_err().to_string();
        assert!(error.contains("so the case was not solved"), "{error}");
        assert!(error.contains("fewer modes"), "{error}");
    }

    #[test]
    fn the_estimate_is_close_to_the_stored_size_and_not_above_it() {
        let folder = tempfile::tempdir().unwrap();
        let mesh = SolidMesh::read(&mesh(folder.path(), 10), &Default::default()).unwrap();
        let held = vec![[true; 3]; mesh.points.iter().filter(|point| point[0] == 0.).count()];
        let printed = |value: f64| format!("{value:.5e}").parse::<f64>().unwrap();
        let movement: Vec<Vector> = mesh
            .points
            .iter()
            .map(|point| {
                [1.3, 2.7, 0.9]
                    .map(|factor| printed(1e-4 * (factor * point[0]).sin() * (1. + point[1])))
            })
            .collect();
        let stress: Vec<[f64; 6]> = (0..mesh.points.len())
            .map(|node| std::array::from_fn(|axis| printed(1e8 * ((7 * node + axis) as f64).sin())))
            .collect();
        let shape = modes::ModeShape {
            printed_value: 1.,
            movement: movement.clone(),
        }
        .scaled_to_one();
        for (stored, fields) in [
            (
                modes::shape_fields(&vec![shape; 6]),
                StoredFields {
                    mode_shapes: 6,
                    ..Default::default()
                },
            ),
            (
                vec![
                    results::point_field("displacement_m", &movement),
                    results::point_field("stress_pa", &stress),
                ],
                StoredFields {
                    movements: 1,
                    values_per_point: 6,
                    ..Default::default()
                },
            ),
        ] {
            let dataset = isogaze_core::Dataset::new(
                1,
                mesh.points.clone(),
                calculix::result_cells(&mesh.elements),
                stored,
            )
            .unwrap();
            let size = serde_json::to_vec(&SolvedDataset::from(dataset))
                .unwrap()
                .len() as u64;
            let fits =
                |limit| require_room(&mesh.points, &mesh.elements, held.iter(), fields, limit);
            fits(size).unwrap();
            assert!(fits(size * 4 / 5).is_err());
        }
    }

    #[test]
    fn every_solid_analysis_is_measured() {
        let folder = tempfile::tempdir().unwrap();
        let mesh = mesh(folder.path(), 4);
        for displacement in ["small", "large"] {
            let document = case(
                json!({"name": "bend", "analysis": "static", "displacement": displacement, "conditions": [
                    {"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]},
                    {"region": "tip", "condition": "surface_force", "force_n": [0.0, 0.0, 1.0]}
                ]}),
                json!({"name": "tip", "quantity": "displacement", "region": "tip",
                    "statistic": "mean", "component": "z", "relative_accuracy": 0.02}),
            );
            let case = PreparedCase::new(document, Some(&mesh), &Default::default()).unwrap();
            let Setup::General(connector) = &case.setup else {
                panic!("a version 3 case has a connector");
            };
            assert!(
                connector
                    .require_storable_result(Solver::Calculix, 1000)
                    .is_err()
            );
        }
    }
}
