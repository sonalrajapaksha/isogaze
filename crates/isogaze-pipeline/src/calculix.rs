use crate::{
    EquationSolver, Evidence, SolveError,
    geometry::*,
    solid::{Elements, SolidSetup},
    tetmesh::EDGES,
};
use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};
use isogaze_verify::{
    EquilibriumResidual, FeaInputs, FeaMeshQuality, FieldAssociation, FieldQuantity, NodalForce,
    ReferenceComparison, RegionCoverage, ResultField, SolverLogSummary,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::Path,
};

pub(crate) const SCRIPT: &str = r#"
version=$(ccx -v 2>&1) || true
grep -Fxq 'This is Version 2.23' <<< "$version" || exit 78
cp /input/beam.inp .
TIMEFORMAT="isogaze_compute_seconds %R"
time ccx -i beam
"#;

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

const TET_CORNERS: [(usize, [usize; 3]); 4] = [
    (0, [1, 2, 3]),
    (1, [0, 3, 2]),
    (2, [0, 1, 3]),
    (3, [0, 2, 1]),
];
const SET_LINE: usize = 12;
const NODES_ON_FIRST_LINE: usize = 14;
pub(crate) const PRINTED_NODES: &str = "_NODES";
const PRINTED_DECIMALS: i32 = 6;

pub(crate) fn write_set(deck: &mut String, header: &str, members: &[usize]) {
    writeln!(deck, "{header}").unwrap();
    for line in members.chunks(SET_LINE) {
        let line: Vec<_> = line.iter().map(|member| (member + 1).to_string()).collect();
        writeln!(deck, "{},", line.join(",")).unwrap();
    }
}

pub(crate) fn write_mesh(deck: &mut String, points: &[Vector], elements: &Elements) {
    write_mixed_mesh(deck, points, elements, &BTreeSet::new());
}

pub(crate) fn write_mixed_mesh(
    deck: &mut String,
    points: &[Vector],
    elements: &Elements,
    fully_integrated: &BTreeSet<usize>,
) {
    deck.push_str("*NODE\n");
    for (index, [x, y, z]) in points.iter().enumerate() {
        writeln!(deck, "{},{x:.10e},{y:.10e},{z:.10e}", index + 1).unwrap();
    }
    let element_type = match elements {
        Elements::Hexahedra(_) => "C3D8I",
        Elements::QuadraticHexahedra(_) => "C3D20R",
        Elements::QuadraticTetrahedra(_) => "C3D10",
    };
    let full_type = match elements {
        Elements::QuadraticHexahedra(_) => "C3D20",
        _ => element_type,
    };
    let mut current = "";
    for (index, cell) in elements.iter().enumerate() {
        let wanted = if fully_integrated.contains(&index) {
            full_type
        } else {
            element_type
        };
        if wanted != current {
            writeln!(deck, "*ELEMENT,TYPE={wanted}").unwrap();
            current = wanted;
        }
        write!(deck, "{}", index + 1).unwrap();
        for (position, node) in cell.iter().enumerate() {
            let separator = if position == NODES_ON_FIRST_LINE {
                ",\n"
            } else {
                ","
            };
            write!(deck, "{separator}{}", node + 1).unwrap();
        }
        deck.push('\n');
    }
}

pub(crate) fn write(setup: &SolidSetup, root: &Path) -> Result<&'static str, SolveError> {
    let mut deck = String::new();
    write_mesh(&mut deck, &setup.points, &setup.elements);
    for (index, section) in setup.sections.iter().enumerate() {
        write_set(
            &mut deck,
            &format!("*ELSET,ELSET=SECTION{index}"),
            &section.elements,
        );
        writeln!(
            deck,
            "*MATERIAL,NAME=MATERIAL{index}\n*ELASTIC\n{:.10e},{:.10e}\n*SOLID SECTION,ELSET=SECTION{index},MATERIAL=MATERIAL{index}",
            section.young_modulus_pa, section.poisson_ratio
        )
        .unwrap();
    }
    for support in &setup.supports {
        write_set(
            &mut deck,
            &format!("*NSET,NSET={}", support.name),
            &support.nodes,
        );
    }
    writeln!(
        deck,
        "*NSET,NSET={PRINTED_NODES},GENERATE\n1,{},1",
        setup.points.len()
    )
    .unwrap();
    deck.push_str("*BOUNDARY\n");
    for support in &setup.supports {
        for axis in (0..3).filter(|&axis| support.axes[axis]) {
            writeln!(deck, "{},{},{}", support.name, axis + 1, axis + 1).unwrap();
        }
    }
    let solver = match setup.equation_solver {
        None => "",
        Some(EquationSolver::Direct) => ",SOLVER=SPOOLES",
        #[cfg(test)]
        Some(EquationSolver::Iterative) => ",SOLVER=ITERATIVE CHOLESKY",
    };
    writeln!(deck, "*STEP\n*STATIC{solver}\n*CLOAD").unwrap();
    for (node, force) in &setup.loads {
        for (axis, component) in force.iter().enumerate() {
            if *component != 0. {
                writeln!(deck, "{},{},{component:.10e}", node + 1, axis + 1).unwrap();
            }
        }
    }
    writeln!(deck, "*NODE PRINT,NSET={PRINTED_NODES}\nRF").unwrap();
    deck.push_str("*NODE FILE\nU,RF\n*EL FILE\nS\n*END STEP\n");
    fs::write(root.join("beam.inp"), deck)?;
    Ok(SCRIPT)
}

fn tuple<const N: usize>(field: &Field, node: usize) -> [f64; N] {
    std::array::from_fn(|component| {
        field
            .values
            .value_f64(node * N + component)
            .unwrap_or(f64::NAN)
    })
}

fn axial_stress([xx, yy, zz, xy, yz, zx]: [f64; 6], [x, y, z]: Vector) -> f64 {
    xx * x * x + yy * y * y + zz * z * z + 2. * (xy * x * y + yz * y * z + zx * z * x)
}

fn reactions(setup: &SolidSetup, forces: &Field) -> Vec<NodalForce> {
    setup
        .constrained_nodes()
        .into_iter()
        .map(|(node, held)| {
            let internal: Vector = tuple(forces, node);
            let applied = setup.loads.get(&node).copied().unwrap_or_default();
            NodalForce {
                node_id: node as u64 + 1,
                position_m: setup.points[node],
                force_n: std::array::from_fn(|axis| {
                    if held[axis] {
                        internal[axis] - applied[axis]
                    } else {
                        0.
                    }
                }),
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct PrintedForce {
    value: f64,
    rounding: f64,
}

pub(crate) fn read_equilibrium_residual(
    setup: &SolidSetup,
    work: &Path,
) -> Result<EquilibriumResidual, SolveError> {
    let forces = read_printed_forces(
        &fs::read_to_string(work.join("beam.dat"))?,
        setup.points.len(),
    )?;
    Ok(equilibrium_residual(setup, &forces))
}

fn equilibrium_residual(setup: &SolidSetup, forces: &[[PrintedForce; 3]]) -> EquilibriumResidual {
    let constrained = setup.constrained_nodes();
    let mut squares = 0.;
    let mut rounding_squares = 0.;
    let mut maximum_n = 0_f64;
    let mut free_degrees_of_freedom = 0;
    for (node, internal) in forces.iter().enumerate() {
        let held = constrained.get(&node).copied().unwrap_or_default();
        let applied = setup.loads.get(&node).copied().unwrap_or_default();
        for axis in (0..3).filter(|&axis| !held[axis]) {
            let residual = internal[axis].value - applied[axis];
            squares += residual * residual;
            rounding_squares += internal[axis].rounding.powi(2);
            maximum_n = maximum_n.max(residual.abs());
            free_degrees_of_freedom += 1;
        }
    }
    EquilibriumResidual {
        norm_n: squares.sqrt(),
        maximum_n,
        output_rounding_norm_n: rounding_squares.sqrt(),
        free_degrees_of_freedom,
    }
}

fn read_printed_forces(text: &str, points: usize) -> Result<Vec<[PrintedForce; 3]>, SolveError> {
    let invalid = || SolveError::Failed("malformed printed nodal forces".into());
    let mut blocks = text
        .split_once("forces (fx,fy,fz)")
        .ok_or_else(invalid)?
        .1
        .split("forces (fx,fy,fz)");
    let block = blocks.next().ok_or_else(invalid)?;
    if blocks.next().is_some() {
        return Err(invalid());
    }
    let mut forces = Vec::with_capacity(points);
    for line in block
        .lines()
        .skip(1)
        .skip_while(|line| line.trim().is_empty())
        .take_while(|line| !line.trim().is_empty())
    {
        let node = line.get(..10).and_then(|text| text.trim().parse().ok());
        if node != Some(forces.len() + 1) || line.trim_end().len() != 52 {
            return Err(invalid());
        }
        let mut row = [PrintedForce {
            value: 0.,
            rounding: 0.,
        }; 3];
        for (axis, component) in row.iter_mut().enumerate() {
            *component = line
                .get(10 + 14 * axis..24 + 14 * axis)
                .and_then(printed_force)
                .ok_or_else(invalid)?;
        }
        forces.push(row);
    }
    if forces.len() == points {
        Ok(forces)
    } else {
        Err(invalid())
    }
}

fn printed_force(text: &str) -> Option<PrintedForce> {
    let text = text.trim();
    let split = text.rfind(['+', '-']).filter(|&index| index > 0)?;
    let (mantissa, exponent) = text.split_at(split);
    let mantissa: f64 = mantissa.trim_end_matches('E').parse().ok()?;
    let exponent: i32 = exponent.parse().ok()?;
    let value = format!("{mantissa}e{exponent}")
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())?;
    Some(PrintedForce {
        value,
        rounding: if mantissa == 0. {
            0.
        } else {
            0.5 * 10_f64.powi(exponent - PRINTED_DECIMALS)
        },
    })
}

pub(crate) fn result_cells(elements: &Elements) -> CellBlock {
    let (kind, arity, connectivity): (u8, u64, Vec<u64>) = match elements {
        Elements::Hexahedra(cells) => (
            12,
            8,
            cells.iter().flatten().map(|&node| node as u64).collect(),
        ),
        Elements::QuadraticHexahedra(cells) => (
            25,
            20,
            cells.iter().flatten().map(|&node| node as u64).collect(),
        ),
        Elements::QuadraticTetrahedra(cells) => (
            24,
            10,
            cells.iter().flatten().map(|&node| node as u64).collect(),
        ),
    };
    let count = connectivity.len() as u64 / arity;
    CellBlock {
        types: vec![kind; count as usize].into(),
        offsets: (1..=count).map(|cell| cell * arity).collect(),
        connectivity: connectivity.into(),
    }
}

pub(crate) fn read(
    setup: &SolidSetup,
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
                read_field(&frd, label, components, setup.points.len())?.into(),
            ),
        });
    }
    let root_reaction_n = reactions(setup, &fields[2])
        .iter()
        .fold([0.; 3], |sum, reaction| add(sum, reaction.force_n));
    let root_stress_pa = setup
        .constrained_nodes()
        .into_keys()
        .map(|node| axial_stress(tuple(&fields[1], node), setup.axis).abs())
        .fold(0., f64::max);
    let tip_displacement_m = setup
        .probe
        .iter()
        .map(|(&node, share)| share * dot(tuple(&fields[0], node), setup.probe_direction))
        .sum();
    let dataset = Dataset::new(
        generation,
        setup.points.clone(),
        result_cells(&setup.elements),
        fields,
    )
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
    setup: &SolidSetup,
    dataset: &Dataset,
    log: &str,
    evidence: &Evidence,
    equilibrium_residual: Option<EquilibriumResidual>,
) -> Result<FeaInputs, SolveError> {
    let &Evidence::Cantilever {
        tip_displacement_m,
        root_stress_pa,
        ..
    } = evidence
    else {
        return Err(SolveError::Failed(
            "FEA verification requires a cantilever result".into(),
        ));
    };
    let points = dataset.points.len();
    if points != setup.points.len() {
        return Err(SolveError::Failed(
            "result mesh does not match the case".into(),
        ));
    }
    let forces = point_field(dataset, "nodal_force_n", 3)?;
    let applied_loads: Vec<_> = setup
        .loads
        .iter()
        .map(|(&node, &force_n)| NodalForce {
            node_id: node as u64 + 1,
            position_m: setup.points[node],
            force_n,
        })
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
        },
        equilibrium_residual,
        mesh: mesh_quality(&setup.points, &setup.elements),
        load_regions: vec![region(&setup.load_name, applied_loads.len())],
        constraint_regions: setup
            .supports
            .iter()
            .map(|support| region(&support.name, support.nodes.len()))
            .collect(),
        rigid_body_modes_constrained: Some(setup.rigid_body_modes_constrained()),
        reactions: reactions(setup, forces),
        applied_loads,
        beam_length_m: setup.length_m,
        fields: vec![
            result_field("displacement_m", 3, FieldQuantity::Displacement, "m")?,
            result_field("stress_pa", 6, FieldQuantity::Stress, "Pa")?,
        ],
        reference: setup
            .expected_displacement_m
            .map(|expected| ReferenceComparison {
                measured: tip_displacement_m,
                expected,
            }),
        reference_beam: setup.reference_beam,
        accuracy: setup.accuracy,
        root_stress_pa: Some(root_stress_pa),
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

pub(crate) fn mesh_quality(points: &[Vector], elements: &Elements) -> Option<FeaMeshQuality> {
    if elements.len() == 0 {
        return None;
    }
    let mut quality = FeaMeshQuality {
        minimum_scaled_jacobian: f64::INFINITY,
        maximum_aspect_ratio: 1.,
        maximum_distortion: 0.,
    };
    for cell in elements.iter() {
        let (corners, ideal_angle, ideal_jacobian): (&[_], f64, f64) = match elements {
            Elements::Hexahedra(_) | Elements::QuadraticHexahedra(_) => (&HEX_CORNERS, 90., 1.),
            Elements::QuadraticTetrahedra(_) => {
                (&TET_CORNERS, 60., std::f64::consts::FRAC_1_SQRT_2)
            }
        };
        let mut shortest = f64::INFINITY;
        let mut longest = 0_f64;
        let mut cell_jacobian = f64::INFINITY;
        for &(corner, neighbours) in corners {
            let origin = points[cell[corner]];
            let mut edges = [[0.; 3]; 3];
            for (edge, neighbour) in edges.iter_mut().zip(neighbours) {
                *edge = subtract(points[cell[neighbour]], origin);
                let length = norm(*edge);
                if !length.is_finite() || length <= 0. {
                    return None;
                }
                shortest = shortest.min(length);
                longest = longest.max(length);
            }
            let [a, b, c] = edges.map(|edge| edge.map(|value| value / norm(edge)));
            let jacobian = (dot(cross(a, b), c) / ideal_jacobian).clamp(-1., 1.);
            cell_jacobian = cell_jacobian.min(jacobian);
            for (first, second) in [(a, b), (b, c), (c, a)] {
                let angle = dot(first, second).clamp(-1., 1.).acos().to_degrees();
                let skew = if angle > ideal_angle {
                    (angle - ideal_angle) / (180. - ideal_angle)
                } else {
                    (ideal_angle - angle) / ideal_angle
                };
                quality.maximum_distortion = quality.maximum_distortion.max(skew);
            }
        }
        if let Ok(cell) = <&[usize; 10]>::try_from(cell) {
            cell_jacobian *= curvature_ratio(cell.map(|node| points[node]));
        }
        quality.minimum_scaled_jacobian = quality.minimum_scaled_jacobian.min(cell_jacobian);
        quality.maximum_aspect_ratio = quality.maximum_aspect_ratio.max(longest / shortest);
    }
    Some(quality)
}

fn curvature_ratio(points: [Vector; 10]) -> f64 {
    let edge = |corner: usize| subtract(points[corner], points[0]);
    let straight = dot(cross(edge(1), edge(2)), edge(3));
    let mut samples = vec![
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    for [a, b] in EDGES {
        let mut middle = [0.; 4];
        (middle[a], middle[b]) = (0.5, 0.5);
        samples.push(middle);
    }
    samples
        .into_iter()
        .map(|at| {
            let along: [Vector; 4] = std::array::from_fn(|corner| {
                let own = scale(points[corner], 4. * at[corner] - 1.);
                EDGES.iter().enumerate().fold(own, |sum, (index, &[a, b])| {
                    let factor = if a == corner {
                        4. * at[b]
                    } else if b == corner {
                        4. * at[a]
                    } else {
                        0.
                    };
                    add(sum, scale(points[index + 4], factor))
                })
            });
            let column = |corner: usize| subtract(along[corner], along[0]);
            dot(cross(column(1), column(2)), column(3)) / straight
        })
        .fold(1., f64::min)
}

pub(crate) fn read_field(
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
    use crate::{Case, Docker, PreparedCase, SolveLimits, Solver};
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
                isogaze_test_support::skip(format!("CalculiX normalization: {error}"));
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06");
        let case = Case::read(&fixtures.join("cantilever.json")).unwrap();
        let result = docker
            .solve(
                &case.stage().unwrap(),
                &PreparedCase::structured(case.clone())
                    .unwrap()
                    .admit()
                    .unwrap(),
                &fixtures,
                SolveLimits::default(),
                &token,
                |_| {},
            )
            .unwrap();

        let inputs = verification_inputs(
            &SolidSetup::structured(&case).unwrap(),
            &result.dataset,
            &result.log,
            &result.evidence,
            None,
        )
        .unwrap();

        let total = |forces: &[NodalForce]| forces.iter().map(|f| f.force_n[2]).sum::<f64>();
        assert_eq!(total(&inputs.applied_loads), -100.);
        assert!((total(&inputs.reactions) - 100.).abs() < 0.01);
        assert_eq!(inputs.load_regions[0].node_count, 9);
        assert_eq!(inputs.constraint_regions[0].node_count, 9);
        assert_eq!(inputs.rigid_body_modes_constrained, Some(true));
        assert_eq!(inputs.solver.converged, Some(true));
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
            let cell = std::array::from_fn(|node| node);
            mesh_quality(&points, &Elements::Hexahedra(vec![cell])).unwrap()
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

    fn unit_tetrahedron() -> [Vector; 10] {
        let corners = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        std::array::from_fn(|node| {
            if node < 4 {
                corners[node]
            } else {
                let [a, b] = EDGES[node - 4];
                midpoint(corners[a], corners[b])
            }
        })
    }

    #[test]
    fn ten_node_tetrahedra_keep_their_middle_nodes_in_the_result() {
        let elements = Elements::QuadraticTetrahedra(vec![std::array::from_fn(|node| node)]);
        let mut points = unit_tetrahedron();
        for (middle, bend) in [(5, 0.1), (8, 0.05), (9, 0.02)] {
            for part in &mut points[middle] {
                *part += bend;
            }
        }
        let square = |[x, y, z]: Vector| x * x + y * y + z * z;
        let field = Field {
            name: "square".into(),
            association: Association::Point,
            components: 1,
            values: NumericBuffer::F64(points.iter().map(|&point| square(point)).collect()),
        };
        let dataset = Dataset::new(1, points.to_vec(), result_cells(&elements), vec![field]);
        let dataset = dataset.unwrap();
        assert_eq!(*dataset.cells.types, [24]);
        assert_eq!(*dataset.cells.connectivity, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        for &middle in &points[4..] {
            let found = isogaze_core::operators::probe(&dataset, middle).unwrap();
            assert!((found.fields[0].values[0] - square(middle)).abs() < 1e-12);
        }
    }

    #[test]
    fn tetrahedral_quality_sees_corner_shape_and_curved_edges() {
        let quality = |points: [Vector; 10]| {
            let cell = std::array::from_fn(|node| node);
            mesh_quality(&points, &Elements::QuadraticTetrahedra(vec![cell])).unwrap()
        };
        let straight = unit_tetrahedron();
        let mut curved = straight;
        curved[4][0] = 0.8;

        let right_angled = quality(straight);
        assert!((right_angled.minimum_scaled_jacobian - 0.5_f64.sqrt()).abs() < 1e-12);
        assert!((right_angled.maximum_aspect_ratio - 2_f64.sqrt()).abs() < 1e-12);
        assert!((right_angled.maximum_distortion - 0.25).abs() < 1e-12);
        assert!(quality(curved).minimum_scaled_jacobian < 0.);
    }

    #[test]
    fn axial_stress_projects_the_tensor_on_the_beam_axis() {
        assert_eq!(axial_stress([7., 1., 2., 3., 4., 5.], [1., 0., 0.]), 7.);
        let diagonal = std::f64::consts::FRAC_1_SQRT_2;
        let shear = axial_stress([0., 0., 0., 3., 0., 0.], [diagonal, diagonal, 0.]);
        assert!((shear - 3.).abs() < 1e-12);
    }
}
