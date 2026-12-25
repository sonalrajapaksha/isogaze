use crate::{
    CliError,
    geometry::examine,
    regions::{Arguments, docker, write_new},
};
use isogaze_pipeline::{CaseDocument, FaceId, ReducedMesh, SolveLimits};
use serde_json::json;

pub(crate) fn solve(arguments: &Arguments) -> Result<(), CliError> {
    let [step, document] = arguments.files()?;
    let CaseDocument::General(case) = CaseDocument::read(document).map_err(CliError::from_case)?
    else {
        return Err(CliError::invalid(
            "Use a version 3 case with a shell section.",
        ));
    };
    let path = step
        .to_str()
        .ok_or_else(|| CliError::invalid("Use a UTF-8 STEP path."))?
        .to_owned();
    let source = examine(&Arguments::parse(&[path], &[])?)?;
    if arguments.option("--skins").is_none() {
        crate::regions::print(&source.document.faces);
        return Ok(());
    }
    let pairs = arguments
        .required("--skins")?
        .split(';')
        .map(|pair| {
            let (a, b) = pair
                .split_once(',')
                .ok_or_else(|| CliError::invalid("Select each skin pair as outer,inner."))?;
            Ok([FaceId(a.into()), FaceId(b.into())])
        })
        .collect::<Result<Vec<_>, CliError>>()?;
    let view = if let Some(text) = arguments.option("--size-m") {
        let size = text
            .parse::<f64>()
            .map_err(|_| CliError::invalid("Choose a positive mesh size in metres."))?;
        let skins = pairs.iter().map(|pair| pair[0].clone()).collect::<Vec<_>>();
        docker()?
            .even_skins(
                &source.document,
                &source.shape,
                &skins,
                size,
                &std::env::temp_dir(),
                SolveLimits::default(),
                &Default::default(),
            )
            .map_err(CliError::from_case)?
    } else {
        source.view
    };
    let mesh = source
        .document
        .mid_surface(&view, &pairs, 100_000)
        .map_err(CliError::from_case)?;
    let ReducedMesh::Sheet {
        points_m,
        triangles,
        borders,
        ..
    } = &mesh
    else {
        return Err(CliError::invalid("Select opposing sheet faces."));
    };
    let mut selections = borders.clone();
    for (axis, letter) in ["x", "y", "z"].iter().enumerate() {
        for (side, sign) in [("min", -1.), ("max", 1.)] {
            let bound = points_m
                .iter()
                .map(|p| sign * p[axis])
                .fold(f64::NEG_INFINITY, f64::max);
            let ids = points_m
                .iter()
                .enumerate()
                .filter_map(|(id, p)| ((sign * p[axis] - bound).abs() <= 1e-10).then_some(id))
                .collect::<Vec<_>>();
            if ids.len() < points_m.len() {
                selections.entry(format!("{letter}_{side}")).or_insert(ids);
            }
        }
    }
    let output = arguments.required("--out")?;
    let result = docker()?
        .solve_reduced(
            &mesh,
            &case,
            &selections,
            &std::env::temp_dir(),
            SolveLimits::default(),
            &Default::default(),
        )
        .map_err(CliError::from_case)?;
    let stresses = result
        .integration_stress_pa
        .iter()
        .map(|(&(cell, point), s)| json!([cell, point, s]))
        .collect::<Vec<_>>();
    write_new(
        output,
        &json!({"source_sha256":source.document.source.sha256,"points_m":points_m,"triangles":triangles,"translations_m":result.translations_m,"forces_n":result.forces_n,"integration_stress_pa":stresses}),
    )
}
