use crate::{Evidence, Patch, Physics, SolveError};
use isogaze_core::{Dataset, vtk_xml::read_vtu_ascii};
use std::{fs, path::Path};

const SCRIPT: &str = r#"
set +e
source /usr/lib/openfoam/openfoam2412/etc/bashrc
set -e
test "${WM_PROJECT_VERSION#v}" = 2412 || exit 78
cp -R /input/. /work/
TIMEFORMAT="isogaze_compute_seconds %R"
time { blockMesh; simpleFoam; }
foamToVTK -ascii -latestTime -no-point-data -fields '(p U)'
for grid in VTK/*/internal.vtu; do
    sed -i '/<FieldData>/,/<\/FieldData>/d' "$grid"
done
"#;

fn dictionary(root: &Path, file: &str, class: &str, body: &str) -> Result<(), SolveError> {
    let object = file.rsplit('/').next().unwrap();
    fs::write(
        root.join(file),
        format!(
            "FoamFile {{ version 2.0; format ascii; class {class}; object {object}; }}\n{body}\n"
        ),
    )?;
    Ok(())
}

pub(crate) fn write(physics: &Physics, root: &Path) -> Result<&'static str, SolveError> {
    let &Physics::Pipe {
        radius_m,
        length_m,
        kinematic_viscosity_m2_s,
        inlet_mean_velocity_m_s,
        axial_cells,
        radial_cells,
        iterations,
        ..
    } = physics
    else {
        unreachable!();
    };
    for name in ["0", "constant", "system"] {
        fs::create_dir(root.join(name))?;
    }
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
    )?;
    dictionary(
        root,
        "constant/transportProperties",
        "dictionary",
        &format!("transportModel Newtonian; nu [0 2 -1 0 0 0 0] {kinematic_viscosity_m2_s};"),
    )?;
    dictionary(
        root,
        "constant/turbulenceProperties",
        "dictionary",
        "simulationType laminar;",
    )?;
    dictionary(
        root,
        "0/U",
        "volVectorField",
        &format!(
            r#"
dimensions [0 1 -1 0 0 0 0];
internalField uniform ({inlet_mean_velocity_m_s} 0 0);
boundaryField {{
    inlet {{ type fixedValue; value uniform ({inlet_mean_velocity_m_s} 0 0); }}
    outlet {{ type zeroGradient; }}
    wall {{ type noSlip; }}
    wedgeMinus {{ type wedge; }}
    wedgePlus {{ type wedge; }}
}}
"#
        ),
    )?;
    dictionary(
        root,
        "0/p",
        "volScalarField",
        r#"
dimensions [0 2 -2 0 0 0 0];
internalField uniform 0;
boundaryField {
    inlet { type zeroGradient; }
    outlet { type fixedValue; value uniform 0; }
    wall { type zeroGradient; }
    wedgeMinus { type wedge; }
    wedgePlus { type wedge; }
}
"#,
    )?;
    let mut functions = String::new();
    for patch in ["inlet", "outlet", "wall", "wedgeMinus", "wedgePlus"] {
        for (operation, field) in [("areaAverage", "p"), ("sum", "phi")] {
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
    writeControl writeTime;
}}
"#
            ));
        }
    }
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
        r#"
ddtSchemes { default steadyState; }
gradSchemes { default Gauss linear; }
divSchemes { default none; div(phi,U) Gauss linearUpwind grad(U); div((nuEff*dev2(T(grad(U))))) Gauss linear; }
laplacianSchemes { default Gauss linear corrected; }
interpolationSchemes { default linear; }
snGradSchemes { default corrected; }
"#,
    )?;
    dictionary(
        root,
        "system/fvSolution",
        "dictionary",
        r#"
solvers {
    p { solver GAMG; smoother GaussSeidel; tolerance 1e-10; relTol 0.01; }
    U { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-11; relTol 0.01; }
}
SIMPLE { nNonOrthogonalCorrectors 0; }
relaxationFactors { fields { p 0.3; } equations { U 0.7; } }
"#,
    )?;
    Ok(SCRIPT)
}

pub(crate) fn read(
    physics: &Physics,
    work: &Path,
    log: &str,
    generation: u64,
) -> Result<(Dataset, Evidence), SolveError> {
    let Physics::Pipe { density_kg_m3, .. } = physics else {
        unreachable!()
    };
    let vtk = work.join("VTK");
    let mut candidates = Vec::new();
    for entry in fs::read_dir(&vtk)? {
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
    let mut patches = Vec::new();
    for name in ["inlet", "outlet", "wall", "wedgeMinus", "wedgePlus"] {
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
            name: name.into(),
            faces,
            area_m2,
            outward_flow_m3_s: flow,
            mean_pressure_pa: pressure.map(|p| p * density_kg_m3),
        });
    }
    let pressure_drop_pa = patches[0]
        .mean_pressure_pa
        .zip(patches[1].mean_pressure_pa)
        .map(|(a, b)| a - b)
        .ok_or_else(|| SolveError::Failed("missing inlet or outlet pressure".into()))?;
    Ok((
        dataset,
        Evidence::Pipe {
            patches,
            pressure_drop_pa,
        },
    ))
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
