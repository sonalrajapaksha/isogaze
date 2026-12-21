use crate::{Evidence, Physics, SolveError};
use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

const SCRIPT: &str = r#"
version=$(ccx -v 2>&1) || true
grep -Fxq 'This is Version 2.23' <<< "$version" || exit 78
cp /input/beam.inp .
TIMEFORMAT="isogaze_compute_seconds %R"
time ccx -i beam
"#;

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
    deck.push_str("*NSET,NSET=ROOT,GENERATE\n1,9,1\n");
    writeln!(
        deck,
        "*NSET,NSET=TIP,GENERATE\n{},{},1",
        mesh.points.len() - 8,
        mesh.points.len()
    )
    .unwrap();
    writeln!(
        deck,
        "*MATERIAL,NAME=SOLID\n*ELASTIC\n{young_modulus_pa:.10e},{poisson_ratio:.10e}"
    )
    .unwrap();
    deck.push_str(
        "*SOLID SECTION,ELSET=BEAM,MATERIAL=SOLID\n*BOUNDARY\nROOT,1,3\n*STEP\n*STATIC\n*CLOAD\n",
    );
    for (offset, weight) in [1., 2., 1., 2., 4., 2., 1., 2., 1.].into_iter().enumerate() {
        let node = mesh.points.len() - 8 + offset;
        let force = -tip_force_n * weight / 16.;
        writeln!(deck, "{node},3,{force:.10e}").unwrap();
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
    for row in (0..9).map(|node| node * 3) {
        for (component, value) in root_reaction_n.iter_mut().enumerate() {
            *value += fields[2].values.value_f64(row + component).unwrap();
        }
    }
    let root_stress_pa = (0..9)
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
