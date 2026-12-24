use crate::{
    Evidence, Patch, Progress, SolveError, SolvedDataset,
    flow::{FlowMesh, FlowSetup, InletVelocity, PatchRole},
    geometry::Vector,
    polymesh::PolyMesh,
};
use isogaze_core::{
    Association, Dataset,
    project::{sha256_bytes, sha256_file},
    vtk_xml::read_vtu_ascii,
};
use isogaze_verify::{
    CfdInputs, CfdMeshQuality, CfdReferenceQuantity, FieldAssociation, FieldQuantity,
    FlowAccuracyInputs, PatchCondition, PatchFlux, ReferenceComparison, ResultField,
};
use std::{collections::BTreeMap, fs, path::Path};

const WEDGE_PATCH_TYPE: &str = "wedge";
const WEDGE_CIRCUMFERENTIAL_VELOCITY: &str = "Uz";
const WEDGE_EXEMPTION: &str = "it is the circumferential velocity of a wedge mesh, which this swirl-free case holds at zero, so its normalized residual is round-off";

const SCRIPT: &str = r#"
set +e
source /usr/lib/openfoam/openfoam2412/etc/bashrc
set -e
if test -d /engine; then
    export PATH="/engine/bin:$PATH"
    export LD_LIBRARY_PATH="/engine/lib:$LD_LIBRARY_PATH"
    export FOAM_ETC=/engine/etc
    test -x /engine/bin/checkMesh
fi
test "${WM_PROJECT_VERSION#v}" = 2412 || exit 78
trap 'find /work -type l -delete' EXIT
cp -Rs /input/. /work/
TIMEFORMAT="isogaze_compute_seconds %R"
time {
    if test -f system/blockMeshDict; then blockMesh; fi
    checkMesh -constant
    simpleFoam
}
latest=$(foamListTimes -latestTime)
for field in p U; do
    sed -n '/^boundaryField/,$p' "$latest/$field" > "/tmp/$field"
    while read -r patch; do
        if condition=$(foamDictionary "/tmp/$field" -entry "boundaryField.$patch.type" -value); then
            printf 'isogaze_patch_condition %s %s %s\n' "$patch" "$field" "$condition"
        fi
    done < patches
done
if test -f polyhedra; then
    mkdir cell_fields
    mv "$latest/p" "$latest/U" cell_fields/
else
    foamToVTK -ascii -latestTime -no-boundary -no-point-data -fields '(p U)'
    for grid in VTK/*/internal.vtu; do
        sed -i '/<FieldData>/,/<\/FieldData>/d' "$grid"
    done
fi
"#;

pub(crate) fn dictionary(
    root: &Path,
    file: &str,
    class: &str,
    body: &str,
) -> Result<(), SolveError> {
    let object = file.rsplit('/').next().unwrap();
    fs::write(
        root.join(file),
        format!(
            "FoamFile {{ version 2.0; format ascii; class {class}; object {object}; }}\n{body}\n"
        ),
    )?;
    Ok(())
}

pub(crate) fn vector([x, y, z]: Vector) -> String {
    format!("({x:e} {y:e} {z:e})")
}

fn velocity_entry(role: &PatchRole) -> String {
    let value = match role {
        PatchRole::Inlet {
            velocity: InletVelocity::Uniform(velocity),
            ..
        }
        | PatchRole::MovingWall(InletVelocity::Uniform(velocity)) => {
            format!(" value uniform {};", vector(*velocity))
        }
        PatchRole::Inlet {
            velocity: InletVelocity::PerFace(velocities),
            ..
        }
        | PatchRole::MovingWall(InletVelocity::PerFace(velocities)) => format!(
            " value nonuniform List<vector> {}\n(\n{}\n);",
            velocities.len(),
            velocities
                .iter()
                .map(|velocity| vector(*velocity))
                .collect::<Vec<_>>()
                .join("\n")
        ),
        _ => String::new(),
    };
    format!("type {};{value}", role.velocity_type())
}

fn pressure_entry(role: &PatchRole, reference: f64) -> String {
    let value = match role {
        PatchRole::Outlet { kinematic_pressure } => {
            format!(" value uniform {:e};", kinematic_pressure - reference)
        }
        _ => String::new(),
    };
    format!("type {};{value}", role.pressure_type())
}

fn field(
    root: &Path,
    name: &str,
    class: &str,
    dimensions: &str,
    initial: &str,
    setup: &FlowSetup,
    entry: impl Fn(&PatchRole) -> String,
) -> Result<(), SolveError> {
    let boundaries: String = setup
        .patches
        .iter()
        .map(|patch| format!("    {} {{ {} }}\n", patch.name, entry(&patch.role)))
        .collect();
    dictionary(
        root,
        &format!("0/{name}"),
        class,
        &format!(
            "dimensions [{dimensions}];\ninternalField uniform {initial};\nboundaryField {{\n{boundaries}}}"
        ),
    )
}

pub(crate) fn write(setup: &FlowSetup, root: &Path) -> Result<&'static str, SolveError> {
    for name in ["0", "constant", "system"] {
        fs::create_dir(root.join(name))?;
    }
    match &setup.mesh {
        &FlowMesh::Wedge {
            radius_m,
            length_m,
            axial_cells,
            radial_cells,
        } => write_wedge(root, radius_m, length_m, axial_cells, radial_cells)?,
        FlowMesh::External(mesh) => mesh.write(&root.join("constant/polyMesh"), |name| {
            setup
                .patches
                .iter()
                .find(|patch| patch.name == name.as_str())
                .map_or("patch", |patch| patch.role.mesh_type())
        })?,
    }
    if matches!(&setup.mesh, FlowMesh::External(mesh) if mesh.has_polyhedra()) {
        fs::write(root.join("polyhedra"), "")?;
    }
    fs::write(
        root.join("patches"),
        setup
            .patches
            .iter()
            .map(|patch| format!("{}\n", patch.name))
            .collect::<String>(),
    )?;
    dictionary(
        root,
        "constant/transportProperties",
        "dictionary",
        &format!(
            "transportModel Newtonian; nu [0 2 -1 0 0 0 0] {:e};",
            setup.kinematic_viscosity_m2_s
        ),
    )?;
    dictionary(
        root,
        "constant/turbulenceProperties",
        "dictionary",
        "simulationType laminar;",
    )?;
    field(
        root,
        "U",
        "volVectorField",
        "0 1 -1 0 0 0 0",
        &vector(setup.initial_velocity),
        setup,
        velocity_entry,
    )?;
    let outlet = setup
        .patches
        .iter()
        .find(|patch| matches!(patch.role, PatchRole::Outlet { .. }));
    let reference = setup.pressure_origin();
    field(
        root,
        "p",
        "volScalarField",
        "0 2 -2 0 0 0 0",
        "0",
        setup,
        |role| pressure_entry(role, reference),
    )?;
    let iterations = setup.numerics.iterations;
    let mut functions = String::new();
    for patch in setup.patches.iter().map(|patch| &patch.name) {
        for (operation, field) in [("areaAverage", "p"), ("sum", "phi")] {
            let pressure_tracking = format!(
                "timeStep; writeInterval 1; timeStart {}",
                crate::pressure_samples::first_iteration(iterations)
            );
            let write_control = if field == "p" {
                pressure_tracking.as_str()
            } else if outlet.is_some_and(|outlet| patch == &outlet.name) && field == "phi" {
                "timeStep; writeInterval 1"
            } else {
                "writeTime"
            };
            functions.push_str(&format!(
                r#"
{patch}_{field} {{
    type surfaceFieldValue;
    libs (fieldFunctionObjects);
    regionType patch;
    name {patch};
    operation {operation};
    fields ({field});
    writeFields false;
    log true;
    writeControl {write_control};
}}
"#
            ));
        }
    }
    functions.push_str(&crate::openfoam_velocity_check::function(iterations));
    dictionary(
        root,
        "system/controlDict",
        "dictionary",
        &format!(
            r#"
application simpleFoam;
startFrom startTime;
startTime 0;
stopAt endTime;
endTime {iterations};
deltaT 1;
writeControl timeStep;
writeInterval {iterations};
writeFormat ascii;
writePrecision 10;
runTimeModifiable false;
functions {{ {functions} }}
"#
        ),
    )?;
    dictionary(
        root,
        "system/fvSchemes",
        "dictionary",
        &format!(
            r#"
ddtSchemes {{ default steadyState; }}
gradSchemes {{ default {}; }}
divSchemes {{ default none; div(phi,U) Gauss {}; div((nuEff*dev2(T(grad(U))))) Gauss linear; }}
laplacianSchemes {{ default Gauss linear corrected; }}
interpolationSchemes {{ default {}; }}
snGradSchemes {{ default corrected; }}
"#,
            setup.numerics.gradient, setup.numerics.convection, setup.numerics.interpolation
        ),
    )?;
    dictionary(
        root,
        "system/fvSolution",
        "dictionary",
        &format!(
            r#"
solvers {{
    p {{ {} tolerance 1e-10; relTol 0.01; }}
    U {{ solver smoothSolver; smoother symGaussSeidel; tolerance 1e-11; relTol 0.01; }}
}}
SIMPLE {{ nNonOrthogonalCorrectors {};{} }}
relaxationFactors {{ fields {{ p {}; }} equations {{ U {}; }} }}
"#,
            setup.numerics.pressure_solver,
            setup.numerics.non_orthogonal_correctors,
            if outlet.is_none() {
                " pRefCell 0; pRefValue 0;"
            } else {
                ""
            },
            setup.numerics.pressure_relaxation,
            setup.numerics.velocity_relaxation
        ),
    )?;
    Ok(SCRIPT)
}

fn write_wedge(
    root: &Path,
    radius_m: f64,
    length_m: f64,
    axial_cells: u32,
    radial_cells: u32,
) -> Result<(), SolveError> {
    let half_angle = 2.5_f64.to_radians();
    let y = radius_m * half_angle.cos();
    let z = radius_m * half_angle.sin();
    dictionary(
        root,
        "system/blockMeshDict",
        "dictionary",
        &format!(
            r#"
scale 1;
vertices ((0 0 0) ({length_m} 0 0) ({length_m} {y} -{z}) (0 {y} -{z})
          (0 {y} {z}) ({length_m} {y} {z}));
blocks (hex (0 1 2 3 0 1 5 4) ({axial_cells} {radial_cells} 1) simpleGrading (1 1 1));
edges ();
boundary
(
    inlet {{ type patch; faces ((0 0 4 3)); }}
    outlet {{ type patch; faces ((1 2 5 1)); }}
    wall {{ type wall; faces ((3 4 5 2)); }}
    wedgeMinus {{ type wedge; faces ((0 3 2 1)); }}
    wedgePlus {{ type wedge; faces ((0 1 5 4)); }}
);
mergePatchPairs ();
"#
        ),
    )
}

fn vtk_dataset(vtk: &Path, generation: u64) -> Result<(Dataset, String), SolveError> {
    let mut candidates = Vec::new();
    for entry in fs::read_dir(vtk)? {
        let path = entry?.path();
        if path.is_dir() {
            let internal = path.join("internal.vtu");
            if internal.is_file() {
                candidates.push(internal);
            }
        } else if path.extension().is_some_and(|ext| ext == "vtu") {
            candidates.push(path);
        }
    }
    let [output] = candidates.as_slice() else {
        return Err(SolveError::Failed(format!(
            "expected one internal VTU, found {}",
            candidates.len()
        )));
    };
    let dataset = read_vtu_ascii(output, generation)
        .map_err(|error| SolveError::Failed(error.to_string()))?;
    Ok((dataset, sha256_file(output)?))
}

fn polyhedral_dataset(
    mesh: &PolyMesh,
    directory: &Path,
    generation: u64,
) -> Result<(SolvedDataset, String), SolveError> {
    let mut digests = String::new();
    let mut read = |name: &str| {
        let text = fs::read_to_string(directory.join(name))?;
        digests.push_str(&sha256_bytes(text.as_bytes()));
        internal_field(&text)
            .ok_or_else(|| SolveError::Failed(format!("the solver field {name} is unreadable")))
    };
    let (pressure, velocity) = (read("p")?, read("U")?);
    Ok((
        SolvedDataset::from_cells(mesh.clone(), generation, pressure, velocity)?,
        sha256_bytes(digests.as_bytes()),
    ))
}

pub(crate) fn internal_field<T: std::str::FromStr>(text: &str) -> Option<Vec<T>> {
    let (_, field) = text.split_once("internalField")?;
    let (list, _) = field
        .trim_start()
        .strip_prefix("nonuniform")?
        .split_once(';')?;
    let (_, values) = list.split_once('(')?;
    values
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
        .filter(|token| !token.is_empty())
        .map(|token| token.parse().ok())
        .collect()
}

pub(crate) fn read(
    setup: &FlowSetup,
    work: &Path,
    log: &str,
    generation: u64,
) -> Result<(SolvedDataset, Evidence, String), SolveError> {
    let (dataset, patches, digest) = read_flow(setup, work, log, generation)?;
    let pressure_drop_pa =
        crate::boundary_flow::from_patches(&patches, &setup.inlet().name, &setup.outlet().name)
            .map(|balance| balance.pressure_drop_pa)
            .ok_or_else(|| SolveError::Failed("missing inlet or outlet pressure".into()))?;
    Ok((
        dataset,
        Evidence::Pipe {
            patches,
            pressure_drop_pa,
            outputs: BTreeMap::new(),
        },
        digest,
    ))
}

pub(crate) fn read_flow(
    setup: &FlowSetup,
    work: &Path,
    log: &str,
    generation: u64,
) -> Result<(SolvedDataset, Vec<Patch>, String), SolveError> {
    let (dataset, digest) = match &setup.mesh {
        FlowMesh::External(mesh) if mesh.has_polyhedra() => {
            polyhedral_dataset(mesh, &work.join("cell_fields"), generation)?
        }
        _ => {
            let (dataset, digest) = vtk_dataset(&work.join("VTK"), generation)?;
            (dataset.into(), digest)
        }
    };
    let reference = setup.pressure_origin();
    let dataset = dataset.with_pressure_origin(reference)?;
    let dataset = match &setup.mesh {
        FlowMesh::External(mesh) => {
            let inlet = setup
                .patches
                .iter()
                .find(|patch| matches!(patch.role, PatchRole::Inlet { .. }));
            if let Some((label, patch)) = inlet.and_then(|inlet| {
                let label = inlet.name.as_str();
                let patch = mesh.patch(&crate::RegionName::new("inlet region", label).ok()?)?;
                Some((label, patch))
            }) {
                let points = inlet_vertices(mesh, patch, &dataset);
                dataset.with_inlet(label, points)
            } else {
                dataset
            }
        }
        FlowMesh::Wedge { .. } => dataset,
    };
    let mut patches = Vec::new();
    for name in setup.patches.iter().map(|patch| &patch.name) {
        let pressure = metric(log, &format!("areaAverage({name}) of p = "));
        let flow = metric(log, &format!("sum({name}) of phi = "));
        let directory = work.join("postProcessing").join(format!("{name}_p"));
        let file = fs::read_dir(directory)?
            .next()
            .ok_or_else(|| SolveError::Failed(format!("missing patch output on {name}")))??;
        let patch = fs::read_to_string(file.path().join("surfaceFieldValue.dat"))?;
        let faces = header(&patch, "Faces")
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| SolveError::Failed(format!("missing face count on {name}: {patch}")))?;
        let area_m2 = header(&patch, "Area")
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| SolveError::Failed(format!("missing area on {name}: {patch}")))?;
        patches.push(Patch {
            name: name.clone(),
            faces,
            area_m2,
            outward_flow_m3_s: flow,
            mean_pressure_pa: pressure.map(|p| (p + reference) * setup.density_kg_m3),
        });
    }
    Ok((dataset, patches, digest))
}

fn header<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (key, value) = line.strip_prefix('#')?.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then_some(value.trim())
    })
}

fn metric(log: &str, label: &str) -> Option<f64> {
    log.lines().rev().find_map(|line| {
        line.trim()
            .strip_prefix(label)?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
    })
}

pub(crate) fn verification_inputs(
    setup: &FlowSetup,
    dataset: &Dataset,
    log: &str,
    progress: &[Progress],
    evidence: &Evidence,
    accuracy: Option<FlowAccuracyInputs>,
) -> CfdInputs {
    let Evidence::Pipe {
        patches,
        pressure_drop_pa,
        ..
    } = evidence
    else {
        unreachable!()
    };
    let mut residual_history = BTreeMap::<String, Vec<f64>>::new();
    for event in progress {
        if let Progress::Residual {
            equation, initial, ..
        } = event
        {
            residual_history
                .entry(equation.clone())
                .or_default()
                .push(*initial);
        }
    }
    let outlet_flow = format!("sum({}) of phi = ", setup.outlet().name);
    let monitor_history = [(
        "outlet_volume_flow".into(),
        log.lines()
            .filter_map(|line| line.trim().strip_prefix(&outlet_flow)?.trim().parse().ok())
            .collect(),
    )]
    .into();
    let mut conditions = BTreeMap::<&str, BTreeMap<String, String>>::new();
    for line in log.lines() {
        if let Some(values) = line.trim().strip_prefix("isogaze_patch_condition ")
            && let [patch, field, condition] =
                values.split_whitespace().collect::<Vec<_>>().as_slice()
        {
            conditions
                .entry(patch)
                .or_default()
                .insert((*field).into(), (*condition).into());
        }
    }
    let wedge_mesh = conditions
        .values()
        .any(|fields| fields.values().any(|kind| kind == WEDGE_PATCH_TYPE));
    let exempt_residuals = wedge_mesh
        .then(|| {
            (
                WEDGE_CIRCUMFERENTIAL_VELOCITY.into(),
                WEDGE_EXEMPTION.into(),
            )
        })
        .into_iter()
        .collect();
    let patch_fluxes = nonempty_patches(log)
        .map(|name| PatchFlux {
            patch: PatchCondition {
                name: name.into(),
                conditions: conditions.remove(name).unwrap_or_default(),
            },
            outward_mass_flow_kg_s: patches
                .iter()
                .find(|patch| patch.name == name)
                .and_then(|patch| patch.outward_flow_m3_s)
                .map(|flow| flow * setup.density_kg_m3),
        })
        .collect();
    let expected_patches = setup
        .patches
        .iter()
        .map(|patch| PatchCondition {
            name: patch.name.clone(),
            conditions: [
                ("p".into(), patch.role.pressure_type().into()),
                ("U".into(), patch.role.velocity_type().into()),
            ]
            .into(),
        })
        .collect();
    let fields = dataset
        .fields
        .iter()
        .filter(|field| field.name == "U")
        .map(|field| ResultField {
            quantity: FieldQuantity::Velocity,
            association: match field.association {
                Association::Point => FieldAssociation::Point,
                Association::Cell => FieldAssociation::Cell,
            },
            unit: "m/s".into(),
            components: field.components,
            values: (0..field.values.len())
                .map(|index| field.values.value_f64(index))
                .collect(),
        })
        .collect();
    CfdInputs {
        residual_history,
        exempt_residuals,
        monitor_history,
        mesh: mesh_quality(log).map(|quality| CfdMeshQuality {
            centres_behind_boundary: match &setup.mesh {
                FlowMesh::External(mesh) => Some(mesh.centres_behind_boundary()),
                FlowMesh::Wedge { .. } => None,
            },
            ..quality
        }),
        patch_fluxes,
        expected_patches,
        fields,
        reference: setup
            .expected_pressure_drop_pa
            .map(|expected| ReferenceComparison {
                measured: *pressure_drop_pa,
                expected,
            }),
        reference_quantity: Some(CfdReferenceQuantity::PressureDrop),
        reference_section: setup.reference_section,
        accuracy,
    }
}

fn nonempty_patches(log: &str) -> impl Iterator<Item = &str> {
    log.lines()
        .skip_while(|line| !line.starts_with("Checking patch topology"))
        .skip(2)
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let mut columns = line.split_whitespace();
            let name = columns.next()?;
            let faces: usize = columns.next()?.parse().ok()?;
            (faces > 0 && name != "\".*\"").then_some(name)
        })
}

pub(crate) fn mesh_quality(log: &str) -> Option<CfdMeshQuality> {
    let value = |marker: &str| {
        let value: f64 = log.lines().find_map(|line| {
            line.split_once(marker)?
                .1
                .split_whitespace()
                .next()?
                .trim_end_matches('.')
                .parse()
                .ok()
        })?;
        value.is_finite().then_some(value)
    };
    Some(CfdMeshQuality {
        minimum_volume_m3: value("Min volume =")?,
        maximum_non_orthogonality_deg: value("Mesh non-orthogonality Max:")?,
        maximum_skewness: value("Max skewness =")?,
        maximum_aspect_ratio: value("Max aspect ratio =")?,
        centres_behind_boundary: None,
    })
}

pub(crate) fn inlet_vertices(
    mesh: &PolyMesh,
    patch: &crate::polymesh::MeshPatch,
    dataset: &Dataset,
) -> Vec<usize> {
    let mut source: Vec<_> = patch
        .faces
        .clone()
        .flat_map(|face| mesh.faces()[face].iter().copied())
        .collect();
    source.sort_unstable();
    source.dedup();
    let span = dataset
        .bounds()
        .map(|bounds| bounds.map(|[lo, hi]| hi - lo))
        .unwrap_or_default();
    let epsilon = span[0].hypot(span[1]).hypot(span[2]) * 1e-6;
    let same_position =
        |a: &[f64; 3], b: &[f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= epsilon);
    if dataset.points.len() >= mesh.points().len()
        && mesh
            .points()
            .iter()
            .zip(dataset.points.iter())
            .all(|(a, b)| same_position(a, b))
    {
        return source;
    }
    let mut coordinates: Vec<_> = source
        .into_iter()
        .map(|index| mesh.points()[index])
        .collect();
    coordinates.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let mut matched = vec![None; coordinates.len()];
    for (index, point) in dataset.points.iter().enumerate() {
        let first = coordinates.partition_point(|other| other[0] < point[0] - epsilon);
        let mut candidates = coordinates[first..]
            .iter()
            .enumerate()
            .take_while(|(_, other)| other[0] <= point[0] + epsilon)
            .filter(|(_, other)| same_position(other, point));
        if let Some((offset, _)) = candidates.next()
            && (candidates.next().is_some() || matched[first + offset].replace(index).is_some())
        {
            return Vec::new();
        }
    }
    matched
        .into_iter()
        .collect::<Option<_>>()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{mesh_quality, verification_inputs};
    use crate::{
        Case, Evidence, PreparedCase, ProgressParser, flow::FlowSetup, verification::thresholds,
    };
    use isogaze_core::{CellBlock, Dataset};
    use isogaze_verify::{Verdict, VerificationInputs, VerificationThresholds, cfd_convergence};

    #[test]
    fn convergence_is_judged_on_initial_residuals() {
        let case = Case::read(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/phase06/pipe.json"),
        )
        .unwrap();
        let prepared = PreparedCase::structured(case.clone()).unwrap();
        let setup = FlowSetup::structured(&case).unwrap();
        let VerificationThresholds::SimpleFoamLaminarDuct(limits) = thresholds(&prepared) else {
            unreachable!()
        };
        let cells = CellBlock {
            types: Vec::new().into(),
            offsets: Vec::new().into(),
            connectivity: Vec::new().into(),
        };
        let dataset = Dataset::new(1, Vec::new(), cells, Vec::new()).unwrap();
        let evidence = Evidence::Pipe {
            patches: Vec::new(),
            pressure_drop_pa: 0.32,
            outputs: Default::default(),
        };
        let check = |initial: &str, velocity_type: &str| {
            let log: String = (1..=3)
                .flat_map(|iteration| {
                    let residual = |equation: &str, initial: &str| {
                        format!(
                            "smoothSolver:  Solving for {equation}, Initial residual = {initial}, Final residual = 5e-08, No Iterations 2\n"
                        )
                    };
                    [
                        format!("Time = {iteration}\n"),
                        residual("Ux", initial),
                        residual("Uy", "1e-07"),
                        residual("Uz", "9e-04"),
                        residual("p", "1e-07"),
                        "sum(outlet) of phi = 2e-06\n".into(),
                    ]
                })
                .chain([format!(
                    "isogaze_patch_condition wedgeMinus U {velocity_type}\n"
                )])
                .collect();
            let mut parser = ProgressParser::default();
            let progress: Vec<_> = log.lines().filter_map(|line| parser.line(line)).collect();
            let inputs = verification_inputs(&setup, &dataset, &log, &progress, &evidence, None);
            cfd_convergence(
                &VerificationInputs::SimpleFoamLaminarDuct(inputs),
                &limits.convergence,
            )
        };

        assert_eq!(check("5e-04", "wedge").verdict, Verdict::Fail);
        let wedge = check("5e-07", "wedge");
        assert_eq!(wedge.verdict, Verdict::Pass);
        assert!(wedge.reason.contains("Uz is exempt"), "{}", wedge.reason);
        assert!(wedge.reason.contains("wedge"), "{}", wedge.reason);
        assert!(wedge.evidence.iter().any(|evidence| {
            evidence.quantity == "exempt_initial_residual.Uz" && evidence.value == Some(9e-4)
        }));
        assert_eq!(check("5e-07", "noSlip").verdict, Verdict::Fail);
    }

    #[test]
    fn check_mesh_parses_sentence_punctuation_after_minimum_volume() {
        let report = "Max aspect ratio = 48.04572888 OK.\n\
            Min volume = 9.457003338e-12. Max volume = 4.444791565e-10.\n\
            Mesh non-orthogonality Max: 0 average: 0\n\
            Max skewness = 0.3307964654 OK.";
        let quality = mesh_quality(report).expect("complete checkMesh quality report");
        assert_eq!(quality.minimum_volume_m3, 9.457003338e-12);
        assert_eq!(quality.maximum_aspect_ratio, 48.04572888);
    }
}
