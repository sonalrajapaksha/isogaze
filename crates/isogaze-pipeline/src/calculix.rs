use crate::{Evidence, Physics, SolveError};
use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};
use isogaze_verify::{
    FeaInputs, FeaMeshQuality, FieldAssociation, FieldQuantity, NodalForce, ReferenceComparison,
    RegionCoverage, ResultField, SolverLogSummary,
};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

const SCRIPT: &str = r#"
version=$(ccx -v 2>&1) || true
grep -Fxq 'This is Version 2.23' <<< "$version" || exit 78
cp /input/beam.inp .
TIMEFORMAT="isogaze_compute_seconds %R"
time ccx -i beam
"#;

const ROOT_SET: &str = "ROOT";
const TIP_SET: &str = "TIP";
const FACE_NODES: usize = 9;
const HEX_CORNERS: [(usize, [usize; 3]); 8] = [
    (0, [1, 3, 4]),
    (1, [2, 0, 5]),
    (2, [3, 1, 6]),
    (3, [0, 2, 7]),
    (4, [7, 5, 0]),
    (5, [4, 6, 1]),
    (6, [5, 7, 2]),
    (7, [6, 4, 3]),
];

struct BeamMesh {
    points: Vec<[f64; 3]>,
    cells: Vec<[u64; 8]>,
}

fn mesh(physics: &Physics) -> BeamMesh {
    let &Physics::Cantilever {
        length_m,
        width_m,
        height_m,
        axial_elements,
        ..
    } = physics
    else {
        unreachable!();
    };
    let mut points = Vec::new();
    let mut cells = Vec::new();
    for i in 0..=axial_elements {
        for j in 0..=2 {
            for k in 0..=2 {
                points.push([
                    length_m * f64::from(i) / f64::from(axial_elements),
                    width_m * (f64::from(j) - 1.0) / 2.0,
                    height_m * (f64::from(k) - 1.0) / 2.0,
                ]);
            }
        }
    }
    for i in 0..u64::from(axial_elements) {
        for j in 0..2 {
            for k in 0..2 {
                let a = i * 9 + j * 3 + k;
                cells.push([a, a + 9, a + 12, a + 3, a + 1, a + 10, a + 13, a + 4]);
            }
        }
    }
    BeamMesh { points, cells }
}

fn tip_loads(points: usize, tip_force_n: f64) -> impl Iterator<Item = (usize, f64)> {
    [1., 2., 1., 2., 4., 2., 1., 2., 1.]
        .into_iter()
        .enumerate()
        .map(move |(offset, weight)| (points - FACE_NODES + offset, -tip_force_n * weight / 16.))
}

pub(crate) fn write(physics: &Physics, root: &Path) -> Result<&'static str, SolveError> {
    let &Physics::Cantilever {
        young_modulus_pa,
        poisson_ratio,
        tip_force_n,
        ..
    } = physics
    else {
        unreachable!();
    };
    let mesh = mesh(physics);
    let mut deck = String::from("*NODE\n");
    for (index, [x, y, z]) in mesh.points.iter().enumerate() {
        writeln!(deck, "{},{x:.10e},{y:.10e},{z:.10e}", index + 1).unwrap();
    }
    deck.push_str("*ELEMENT, TYPE=C3D8I, ELSET=BEAM\n");
    for (index, cell) in mesh.cells.iter().enumerate() {
        write!(deck, "{}", index + 1).unwrap();
        for node in cell {
            write!(deck, ",{}", node + 1).unwrap();
        }
        deck.push('\n');
    }
    writeln!(deck, "*NSET,NSET={ROOT_SET},GENERATE\n1,{FACE_NODES},1").unwrap();
    writeln!(
        deck,
        "*NSET,NSET={TIP_SET},GENERATE\n{},{},1",
        mesh.points.len() - FACE_NODES + 1,
        mesh.points.len()
    )
    .unwrap();
    writeln!(
        deck,
        "*MATERIAL,NAME=SOLID\n*ELASTIC\n{young_modulus_pa:.10e},{poisson_ratio:.10e}"
    )
    .unwrap();
    writeln!(
        deck,
        "*SOLID SECTION,ELSET=BEAM,MATERIAL=SOLID\n*BOUNDARY\n{ROOT_SET},1,3\n*STEP\n*STATIC\n*CLOAD"
    )
    .unwrap();
    for (node, force) in tip_loads(mesh.points.len(), tip_force_n) {
        writeln!(deck, "{},3,{force:.10e}", node + 1).unwrap();
    }
    deck.push_str("*NODE FILE\nU,RF\n*EL FILE\nS\n*END STEP\n");
    fs::write(root.join("beam.inp"), deck)?;
    Ok(SCRIPT)
}

pub(crate) fn read(
    physics: &Physics,
    work: &Path,
    log: &str,
    generation: u64,
) -> Result<(Dataset, Evidence), SolveError> {
    if !log.contains("Job finished") || log.contains("*ERROR") {
        return Err(SolveError::Failed(
            "CalculiX did not finish the static step".into(),
        ));
    }
    let frd = fs::read_to_string(work.join("beam.frd"))?;
    let mesh = mesh(physics);
    let mut fields = Vec::new();
    for (label, name, components) in [
        ("DISP", "displacement_m", 3),
        ("STRESS", "stress_pa", 6),
        ("FORC", "nodal_force_n", 3),
    ] {
        fields.push(Field {
            name: name.into(),
            association: Association::Point,
            components,
            values: NumericBuffer::F64(
                read_field(&frd, label, components, mesh.points.len())?.into(),
            ),
        });
    }
    let mut root_reaction_n = [0.; 3];
    for row in (0..FACE_NODES).map(|node| node * 3) {
        for (component, value) in root_reaction_n.iter_mut().enumerate() {
            *value += fields[2].values.value_f64(row + component).unwrap();
        }
    }
    let root_stress_pa = (0..FACE_NODES)
        .map(|node| fields[1].values.value_f64(node * 6).unwrap().abs())
        .fold(0., f64::max);
    let tip_displacement_m = fields[0]
        .values
        .value_f64((mesh.points.len() - 5) * 3 + 2)
        .unwrap();
    let count = mesh.cells.len();
    let cells = CellBlock {
        types: vec![12; count].into(),
        offsets: (1..=count as u64).map(|n| 8 * n).collect(),
        connectivity: mesh.cells.into_iter().flatten().collect(),
    };
    let dataset = Dataset::new(generation, mesh.points, cells, fields)
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    Ok((
        dataset,
        Evidence::Cantilever {
            tip_displacement_m,
            root_stress_pa,
            root_reaction_n,
        },
    ))
}

pub(crate) fn verification_inputs(
    physics: &Physics,
    dataset: &Dataset,
    log: &str,
    evidence: &Evidence,
) -> Result<FeaInputs, SolveError> {
    let (
        &Physics::Cantilever {
            length_m,
            width_m,
            height_m,
            young_modulus_pa,
            tip_force_n,
            ..
        },
        &Evidence::Cantilever {
            tip_displacement_m, ..
        },
    ) = (physics, evidence)
    else {
        return Err(SolveError::Failed(
            "FEA verification requires a cantilever case and result".into(),
        ));
    };
    let points = dataset.points.len();
    if points != mesh(physics).points.len() {
        return Err(SolveError::Failed(
            "result mesh does not match the cantilever case".into(),
        ));
    }
    let forces = point_field(dataset, "nodal_force_n", 3)?;
    let nodal_force = |node: usize, force_n| NodalForce {
        node_id: node as u64 + 1,
        position_m: dataset.points[node],
        force_n,
    };
    let reactions = (0..FACE_NODES)
        .map(|node| {
            let mut force_n = [0.; 3];
            for (component, value) in force_n.iter_mut().enumerate() {
                *value = forces
                    .values
                    .value_f64(node * 3 + component)
                    .ok_or_else(|| SolveError::Failed("missing root reaction".into()))?;
            }
            Ok(nodal_force(node, force_n))
        })
        .collect::<Result<Vec<_>, SolveError>>()?;
    let applied_loads: Vec<_> = tip_loads(points, tip_force_n)
        .map(|(node, force)| nodal_force(node, [0., 0., force]))
        .collect();
    let region = |name: &str, node_count| RegionCoverage {
        name: name.into(),
        node_count,
    };
    let result_field = |name, components, quantity, unit: &str| {
        let field = point_field(dataset, name, components)?;
        Ok::<_, SolveError>(ResultField {
            quantity,
            association: FieldAssociation::Point,
            unit: unit.into(),
            components,
            values: (0..points * components)
                .map(|index| field.values.value_f64(index).filter(|v| v.is_finite()))
                .collect(),
        })
    };
    let completed = log.contains("Static analysis was selected")
        && log.contains("Job finished")
        && !log.contains("*ERROR");
    Ok(FeaInputs {
        solver: SolverLogSummary {
            converged: Some(completed),
            residual_force_norm_n: None,
        },
        mesh: mesh_quality(dataset),
        load_regions: vec![region(TIP_SET, applied_loads.len())],
        constraint_regions: vec![region(ROOT_SET, reactions.len())],
        rigid_body_modes_constrained: Some(spans_a_plane(&dataset.points[..FACE_NODES])),
        reactions,
        applied_loads,
        beam_length_m: length_m,
        fields: vec![
            result_field("displacement_m", 3, FieldQuantity::Displacement, "m")?,
            result_field("stress_pa", 6, FieldQuantity::Stress, "Pa")?,
        ],
        reference: Some(ReferenceComparison {
            measured: tip_displacement_m,
            expected: -tip_force_n * length_m.powi(3)
                / (3. * young_modulus_pa * (width_m * height_m.powi(3) / 12.)),
        }),
    })
}

fn point_field<'a>(
    dataset: &'a Dataset,
    name: &str,
    components: usize,
) -> Result<&'a Field, SolveError> {
    dataset
        .fields
        .iter()
        .find(|field| {
            field.name == name
                && field.association == Association::Point
                && field.components == components
        })
        .ok_or_else(|| SolveError::Failed(format!("result lacks the {name} point field")))
}

fn spans_a_plane(points: &[[f64; 3]]) -> bool {
    let Some((&origin, rest)) = points.split_first() else {
        return false;
    };
    rest.iter().enumerate().any(|(index, &first)| {
        rest[index + 1..]
            .iter()
            .any(|&second| norm(cross(subtract(first, origin), subtract(second, origin))) > 0.)
    })
}

fn mesh_quality(dataset: &Dataset) -> Option<FeaMeshQuality> {
    let cells = &dataset.cells;
    if cells.types.is_empty()
        || cells.types.iter().any(|&kind| kind != 12)
        || cells.connectivity.len() != cells.types.len() * 8
    {
        return None;
    }
    let mut quality = FeaMeshQuality {
        minimum_scaled_jacobian: f64::INFINITY,
        maximum_aspect_ratio: 1.,
        maximum_distortion: 0.,
    };
    for cell in cells.connectivity.chunks_exact(8) {
        let mut shortest = f64::INFINITY;
        let mut longest = 0_f64;
        for (corner, neighbours) in HEX_CORNERS {
            let point = |local: usize| dataset.points.get(cell[local] as usize).copied();
            let origin = point(corner)?;
            let mut edges = [[0.; 3]; 3];
            for (edge, neighbour) in edges.iter_mut().zip(neighbours) {
                *edge = subtract(point(neighbour)?, origin);
                let length = norm(*edge);
                if !length.is_finite() || length <= 0. {
                    return None;
                }
                shortest = shortest.min(length);
                longest = longest.max(length);
            }
            let [a, b, c] = edges.map(|edge| edge.map(|value| value / norm(edge)));
            let jacobian = dot(cross(a, b), c).clamp(-1., 1.);
            quality.minimum_scaled_jacobian = quality.minimum_scaled_jacobian.min(jacobian);
            for (first, second) in [(a, b), (b, c), (c, a)] {
                let angle = dot(first, second).clamp(-1., 1.).acos().to_degrees();
                quality.maximum_distortion =
                    quality.maximum_distortion.max((angle - 90.).abs() / 90.);
            }
        }
        quality.maximum_aspect_ratio = quality.maximum_aspect_ratio.max(longest / shortest);
    }
    Some(quality)
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn cross([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn dot([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> f64 {
    ax * bx + ay * by + az * bz
}

fn norm([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}

fn read_field(
    frd: &str,
    target: &str,
    components: usize,
    points: usize,
) -> Result<Vec<f64>, SolveError> {
    let mut active = false;
    let mut values = BTreeMap::new();
    let invalid = || SolveError::Failed(format!("malformed FRD {target} field"));
    for line in frd.lines() {
        if let Some(header) = line.strip_prefix(" -4") {
            active = header.split_whitespace().next() == Some(target);
            if active {
                values.clear();
            }
        } else if active && line.starts_with(" -3") {
            active = false;
        } else if active && line.starts_with(" -1") {
            let node = line
                .get(3..13)
                .and_then(|s| s.trim().parse::<usize>().ok())
                .filter(|node| (1..=points).contains(node))
                .ok_or_else(invalid)?;
            let mut row = Vec::with_capacity(components);
            for component in 0..components {
                let start = 13 + 12 * component;
                let value = line
                    .get(start..start + 12)
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .ok_or_else(invalid)?;
                row.push(value);
            }
            if values.insert(node, row).is_some() {
                return Err(invalid());
            }
        }
    }
    if active || values.len() != points {
        return Err(invalid());
    }
    Ok(values.into_values().flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Case, Docker, SolveLimits, Solver};
    use isogaze_core::graph::CancellationToken;

    #[test]
    fn real_cantilever_result_normalizes_to_verification_inputs() {
        let token = CancellationToken::default();
        let docker = match Docker::local().and_then(|docker| {
            docker.discover(Solver::Calculix, &token)?;
            Ok(docker)
        }) {
            Ok(docker) => docker,
            Err(error @ (SolveError::Unavailable(_) | SolveError::Unsupported(_))) => {
                eprintln!("skipping CalculiX normalization: {error}");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06");
        let case = Case::read(&fixtures.join("cantilever.json")).unwrap();
        let result = docker
            .execute(
                &case.stage().unwrap(),
                &case,
                &fixtures,
                SolveLimits::default(),
                &token,
            )
            .unwrap();

        let inputs = verification_inputs(
            &case.physics,
            &result.dataset,
            &result.log,
            &result.evidence,
        )
        .unwrap();

        let total = |forces: &[NodalForce]| forces.iter().map(|f| f.force_n[2]).sum::<f64>();
        assert_eq!(total(&inputs.applied_loads), -100.);
        assert!((total(&inputs.reactions) - 100.).abs() < 0.01);
        assert_eq!(inputs.load_regions[0].node_count, 9);
        assert_eq!(inputs.constraint_regions[0].node_count, 9);
        assert_eq!(inputs.rigid_body_modes_constrained, Some(true));
        assert_eq!(inputs.solver.converged, Some(true));
        assert_eq!(inputs.solver.residual_force_norm_n, None);
        let mesh = inputs.mesh.unwrap();
        assert!((mesh.minimum_scaled_jacobian - 1.).abs() < 1e-12);
        assert!((mesh.maximum_aspect_ratio - 1.25).abs() < 1e-12);
        assert!(mesh.maximum_distortion < 1e-6);
        let reference = inputs.reference.unwrap();
        assert!((reference.expected + 100. / 134_400.).abs() < 1e-12);
        assert!((reference.measured / reference.expected - 1.).abs() < 0.03);
    }

    #[test]
    fn mesh_quality_measures_element_geometry() {
        let hex = |points: Vec<[f64; 3]>| {
            let cells = CellBlock {
                types: vec![12].into(),
                offsets: vec![8].into(),
                connectivity: (0..8).collect(),
            };
            mesh_quality(&Dataset::new(1, points, cells, Vec::new()).unwrap()).unwrap()
        };
        let sheared = |top: f64| {
            vec![
                [0., 0., 0.],
                [2., 0., 0.],
                [2., 1., 0.],
                [0., 1., 0.],
                [1., 0., top],
                [3., 0., top],
                [3., 1., top],
                [1., 1., top],
            ]
        };

        let upright = hex(sheared(1.));
        let inverted = hex(sheared(-1.));

        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        assert!((upright.minimum_scaled_jacobian - diagonal).abs() < 1e-12);
        assert!((upright.maximum_aspect_ratio - 2.).abs() < 1e-12);
        assert!((upright.maximum_distortion - 0.5).abs() < 1e-12);
        assert!((inverted.minimum_scaled_jacobian + diagonal).abs() < 1e-12);
    }
}
