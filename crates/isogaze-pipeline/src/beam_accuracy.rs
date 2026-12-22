use crate::{
    SolidCase, SolidCondition, geometry::*, solid::TRANSVERSE_TOLERANCE, tetmesh::TetMesh,
};
use isogaze_verify::{BeamAccuracyInputs, ReferenceBeam};

const BOX_ROUNDING: f64 = 4. * COORDINATE_ROUNDING;

pub(crate) fn inputs(case: &SolidCase, mesh: &TetMesh) -> Option<BeamAccuracyInputs> {
    let [material] = case.materials.as_slice() else {
        return None;
    };
    let mut fixed = Vec::new();
    let mut loaded = Vec::new();
    for boundary in &case.boundaries {
        match boundary.condition {
            SolidCondition::Fixed { axes } => fixed.push((mesh.surface(&boundary.region)?, axes)),
            SolidCondition::SurfaceForce { force_n } => {
                loaded.push((mesh.surface(&boundary.region)?, force_n));
            }
            SolidCondition::TractionFree => {}
        }
    }
    let ([(root, [true, true, true])], [(tip, force_n)]) = (fixed.as_slice(), loaded.as_slice())
    else {
        return None;
    };
    let [root, tip] = [root, tip].map(|surface| mesh.share(surface));
    let span = subtract(tip.centroid, root.centroid);
    let axis = unit(span)?;
    let force = unit(*force_n)?;
    if dot(axis, force).abs() > TRANSVERSE_TOLERANCE {
        return None;
    }
    let across = unit(cross(axis, force))?;
    let along_force = cross(across, axis);
    let [length_m, width_m, height_m] =
        [axis, across, along_force].map(|direction| extent_along(&mesh.points, direction));
    let end = width_m * height_m;
    let surface = 2. * (end + length_m * (width_m + height_m));
    let close = |value: f64, expected: f64| (value / expected - 1.).abs() <= BOX_ROUNDING;
    let is_solid_box = close(mesh.volume(), end * length_m)
        && close(mesh.exterior_area(), surface)
        && close(norm(span), length_m)
        && close(root.area, end)
        && close(tip.area, end);
    is_solid_box.then(|| BeamAccuracyInputs {
        beam: ReferenceBeam {
            length_m,
            width_m,
            height_m,
            poisson_ratio: material.poisson_ratio,
        },
        thinnest_side_to_longest_edge: width_m.min(height_m) / mesh.longest_edge(),
    })
}

fn extent_along(points: &[Vector], direction: Vector) -> f64 {
    let (low, high) = points
        .iter()
        .map(|&point| dot(point, direction))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
            (low.min(at), high.max(at))
        });
    high - low
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CaseDocument, PreparedCase, Template, prepared::Setup, test_meshes};
    use serde_json::{Value, json};

    fn measured(
        mesh: &test_meshes::Tets,
        change: impl FnOnce(&mut Value),
    ) -> Option<BeamAccuracyInputs> {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("beam-mesh.inp");
        test_meshes::write_deck_mesh(
            mesh,
            &file,
            ["root", "tip", "sides"],
            "beam",
            test_meshes::end_or_side(1.),
        );
        let mut document: Value =
            serde_json::from_str(Template::LinearCantilever.document()).unwrap();
        document.as_object_mut().unwrap().remove("reference");
        change(&mut document);
        let document = CaseDocument::parse(document.to_string().as_bytes()).unwrap();
        let case = PreparedCase::new(document, Some(&file), &Default::default()).unwrap();
        let Setup::Solid(solid) = case.setup else {
            unreachable!()
        };
        solid.accuracy
    }

    fn with_force(force: [f64; 3]) -> impl FnOnce(&mut Value) {
        move |document| document["boundaries"][1]["force_n"] = json!(force)
    }

    #[test]
    fn a_solid_box_clamped_at_one_end_is_measured_from_its_mesh() {
        let mesh = test_meshes::beam(1., 0.08, 0.04, 2, 40);
        let found = measured(&mesh, with_force([0., 0., -100.])).unwrap();
        assert!((found.beam.length_m - 1.).abs() < 1e-9);
        assert!((found.beam.width_m - 0.08).abs() < 1e-9);
        assert!((found.beam.height_m - 0.04).abs() < 1e-9);
        assert_eq!(found.beam.poisson_ratio, 0.3);
        let edge = longest_edge(&mesh);
        assert!((found.thinnest_side_to_longest_edge / (0.04 / edge) - 1.).abs() < 1e-6);

        let sideways = measured(&mesh, with_force([0., 100., 0.])).unwrap();
        assert!((sideways.beam.width_m - 0.04).abs() < 1e-9);
    }

    fn longest_edge(mesh: &test_meshes::Tets) -> f64 {
        mesh.cells
            .iter()
            .flat_map(|cell| (0..4).flat_map(move |a| (0..a).map(move |b| [cell[a], cell[b]])))
            .map(|[a, b]| norm(subtract(mesh.points[a], mesh.points[b])))
            .fold(0., f64::max)
    }

    #[test]
    fn neither_many_thin_layers_nor_a_fine_free_end_hide_large_elements() {
        let thin = measured(&test_meshes::beam(1., 0.04, 0.04, 1, 235), |_| {}).unwrap();
        assert!(thin.thinnest_side_to_longest_edge < 0.75);

        let mut coarse_root = test_meshes::beam(1., 0.04, 0.04, 2, 50);
        for [x, _, _] in &mut coarse_root.points {
            *x = 1. - (1. - *x).powi(2);
        }
        let even = measured(&test_meshes::beam(1., 0.04, 0.04, 2, 50), |_| {}).unwrap();
        let graded = measured(&coarse_root, |_| {}).unwrap();
        assert!(graded.thinnest_side_to_longest_edge < 0.9 * even.thinnest_side_to_longest_edge);
    }

    #[test]
    fn other_solids_and_loads_are_not_that_beam() {
        let solid = test_meshes::beam(1., 0.04, 0.04, 4, 10);
        assert!(measured(&solid, |_| {}).is_some());
        assert!(measured(&solid, with_force([0., 70., -70.])).is_none());
        assert!(measured(&solid, with_force([100., 0., -100.])).is_none());

        let mut tapered = test_meshes::beam(1., 0.04, 0.04, 4, 10);
        for [x, y, _] in &mut tapered.points {
            *y *= 1. - 0.1 * *x;
        }
        assert!(measured(&tapered, |_| {}).is_none());

        let mut hollow = test_meshes::beam(1., 0.04, 0.04, 4, 10);
        let points = hollow.points.clone();
        hollow.cells.retain(|cell| {
            let centre =
                |axis: usize| cell.iter().map(|&node| points[node][axis]).sum::<f64>() / 4.;
            centre(1).abs() > 0.01 || centre(2).abs() > 0.01 || (centre(0) - 0.5).abs() > 0.15
        });
        assert!(measured(&hollow, |_| {}).is_none());
    }

    #[test]
    fn a_box_split_into_unbonded_layers_is_not_that_beam() {
        let mut split = test_meshes::beam(1., 0.04, 0.04, 4, 10);
        let middle: Vec<usize> = (0..split.points.len())
            .filter(|&node| split.points[node][2].abs() < 1e-9 && split.points[node][0] > 0.)
            .collect();
        let points = split.points.clone();
        let first_copy = points.len();
        split.points.extend(middle.iter().map(|&node| points[node]));
        for cell in &mut split.cells {
            if cell.iter().map(|&node| points[node][2]).sum::<f64>() > 0. {
                for node in cell {
                    if let Some(copy) = middle.iter().position(|shared| shared == node) {
                        *node = first_copy + copy;
                    }
                }
            }
        }
        assert!(measured(&split, |_| {}).is_none());
    }
}
