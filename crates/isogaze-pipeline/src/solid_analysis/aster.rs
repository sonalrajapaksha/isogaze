use super::SolidModel;
use crate::geometry::{Vector, norm, scale};
use crate::{SolveError, general::ConditionKind, solid::Elements, verification::ResultSources};
use std::{collections::BTreeMap, fmt::Write, fs, path::Path};

pub(super) fn write(model: &SolidModel, directory: &Path) -> Result<&'static str, SolveError> {
    write_step(model, directory, None, None)
}

pub(super) fn write_step(
    model: &SolidModel,
    directory: &Path,
    dynamic: Option<(&crate::general::Step, Vec<f64>)>,
    increments: Option<u32>,
) -> Result<&'static str, SolveError> {
    let mesh = &model.mesh;
    if mesh.points.len() > 9_999_999 || mesh.elements.len() > 9_999_999 {
        return Err(SolveError::Unsupported(
            "Choose a coarser mesh. Code_Aster mesh labels must fit in eight characters.".into(),
        ));
    }
    let mut text = String::from("TITRE\nIsogaze\nFINSF\nCOOR_3D\n");
    for (node, [x, y, z]) in mesh.points.iter().enumerate() {
        writeln!(text, "N{node} {x:e} {y:e} {z:e}").unwrap();
    }
    let element = match &mesh.elements {
        Elements::Hexahedra(_) => "HEXA8",
        Elements::QuadraticHexahedra(_) => "HEXA20",
        Elements::QuadraticTetrahedra(_) => "TETRA10",
    };
    writeln!(text, "FINSF\n{element}").unwrap();
    for (cell, nodes) in mesh.elements.iter().enumerate() {
        write!(text, "M{cell}").unwrap();
        let mut connectivity = nodes.to_vec();
        if matches!(&mesh.elements, Elements::QuadraticHexahedra(_)) {
            connectivity[12..].rotate_left(4);
        }
        for group in connectivity.chunks(6) {
            for node in group {
                write!(text, " N{node}").unwrap();
            }
            text.push('\n');
        }
    }
    text.push_str("FINSF\n");
    let mut materials = Vec::new();
    for (index, body) in model.bodies.iter().enumerate() {
        let law = body.material.elastic.as_ref().ok_or_else(|| {
            SolveError::Unsupported("Choose an isotropic elastic material for Code_Aster.".into())
        })?;
        materials.push((
            law.young_modulus_pa,
            law.poisson_ratio,
            body.material.density_kg_m3,
        ));
        writeln!(text, "GROUP_MA\nB{index}").unwrap();
        for cell in &body.elements {
            writeln!(text, "M{cell}").unwrap();
        }
        text.push_str("FINSF\n");
    }
    let step = &model.case.steps()[0];
    let modes = match step.analysis {
        crate::general::Analysis::Frequency { modes, .. }
        | crate::general::Analysis::Buckling { modes } => modes,
        _ => 0,
    };
    let buckling = matches!(step.analysis, crate::general::Analysis::Buckling { .. });
    if modes > 0 && dynamic.is_none() && model.case.steps().len() != 1 {
        return Err(SolveError::Unsupported(
            "Use a single step. The Code_Aster modal connector requires an unloaded base state."
                .into(),
        ));
    }
    let mut held: BTreeMap<usize, [Option<f64>; 3]> = model
        .held_axes(step)
        .into_iter()
        .map(|(node, axes)| (node, axes.map(|axis| axis.then_some(0.))))
        .collect();
    for (surface, condition) in model.on_surfaces(step) {
        if let ConditionKind::Displacement { displacement_m } = condition.kind {
            for node in &surface.measure.nodes {
                let axes = held.entry(*node).or_default();
                for (axis, value) in axes.iter_mut().zip(displacement_m) {
                    if value.is_some() {
                        *axis = value;
                    }
                }
            }
        }
    }
    let loads = model.applied_loads(dynamic.as_ref().map_or(step, |(loaded, _)| loaded));
    let sweep = dynamic.map(|(_, values)| values);
    let mut plastic = Vec::new();
    if increments.is_some() {
        for body in &model.bodies {
            if let Some(law) = &body.material.plastic {
                if model.bodies.len() != 1
                    || law.hardening != crate::general::Hardening::Isotropic
                    || law.curve.iter().any(|p| p.temperature_k.is_some())
                {
                    return Err(SolveError::Unsupported("Choose one isotropic hardening curve at constant temperature for Code_Aster.".into()));
                }
                for point in &law.curve {
                    plastic.extend([
                        point.plastic_strain + point.true_stress_pa / materials[0].0,
                        point.true_stress_pa,
                    ]);
                }
            }
        }
    }
    if modes > 0 && !buckling && sweep.is_none() && !loads.is_empty() {
        return Err(SolveError::Unsupported("Remove the forces before computing natural frequencies, or select a prestressed frequency case.".into()));
    }
    for node in held
        .keys()
        .chain(loads.keys().filter(|node| !held.contains_key(node)))
    {
        writeln!(text, "GROUP_NO\nG{node}\nN{node}\nFINSF").unwrap();
    }
    text.push_str("FIN\n");
    fs::write(directory.join("mesh.mail"), text)?;
    fs::write(
        directory.join("model.json"),
        serde_json::json!({"plastic":plastic,"increments":increments,"sweep":sweep,"buckling":buckling,"modes":modes,"materials":materials,"loads":loads,"held":held})
            .to_string(),
    )?;
    fs::write(directory.join("solve.py"), include_str!("aster.py"))?;
    Ok(
        "source /engine/bin/aster-env\ncp /input/mesh.mail fort.20\n/engine/bin/aster -P -B /input/solve.py",
    )
}

pub(super) fn read<T: serde::de::DeserializeOwned>(
    work: &Path,
    log: &str,
) -> Result<(T, ResultSources), SolveError> {
    if !log.contains("ARRET NORMAL") {
        return Err(SolveError::Failed(
            "Code_Aster stopped before writing the results. Check the material, mesh and supports."
                .into(),
        ));
    }
    let path = work.join("fields.json");
    let fields = serde_json::from_slice(&fs::read(&path)?)
        .map_err(|error| SolveError::Failed(format!("Invalid Code_Aster result: {error}")))?;
    Ok((
        fields,
        ResultSources::single(isogaze_core::project::sha256_file(path)?),
    ))
}

pub(super) fn normalize(
    shapes: &mut [Vec<Vector>],
    points: usize,
    count: usize,
) -> Result<(), SolveError> {
    if shapes.len() != count || shapes.iter().any(|shape| shape.len() != points) {
        return Err(SolveError::Failed("Code_Aster returned incomplete mode shapes. Reduce the number of modes or refine the mesh.".into()));
    }
    for shape in shapes {
        let largest = shape.iter().map(|&u| norm(u)).fold(0., f64::max);
        if !largest.is_finite() || largest <= 0. {
            return Err(SolveError::Failed(
                "Code_Aster returned an empty mode. Check the supports.".into(),
            ));
        }
        for value in shape {
            *value = scale(*value, 1. / largest);
        }
    }
    Ok(())
}
