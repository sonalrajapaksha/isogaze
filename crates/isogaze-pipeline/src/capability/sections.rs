use super::run::{Runner, read_document, read_json};
use crate::{
    GeneralCase, ReducedMesh, SolveError, SolveGrant,
    general::{ConditionKind, Section, Target},
};
use isogaze_verify::{
    CaseEvidence, CaseOutcome, Comparison, Conditions, Covered, Parameter, Reference,
};
use std::{collections::BTreeMap, path::Path};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Rectangle {
    length_m: f64,
    width_m: f64,
    thickness_m: f64,
    divisions: usize,
    #[serde(default)]
    linearly_increasing: bool,
}

fn rectangular_mesh(
    section: Section,
    length: f64,
    width: f64,
    thickness: f64,
    n: usize,
) -> (ReducedMesh, Vec<usize>, Vec<usize>) {
    let line = |y: f64| (0..=n).map(move |i| [length * i as f64 / n as f64, y, 0.]);
    match section {
        Section::Shell { .. } | Section::Membrane { .. } => {
            let mesh = ReducedMesh::Shell {
                points_m: line(0.).chain(line(width)).collect(),
                quads: (0..n).map(|i| [i, i + 1, i + n + 2, i + n + 1]).collect(),
                thickness_m: thickness,
            };
            (mesh, vec![0, n + 1], vec![n, 2 * n + 1])
        }
        Section::Beam { .. } | Section::Truss { .. } => {
            let mesh = ReducedMesh::Beam {
                points_m: line(0.).collect(),
                segments: (0..n).map(|i| [i, i + 1]).collect(),
                section_m: [thickness, width],
            };
            (mesh, vec![0], vec![n])
        }
    }
}

fn graded_weights(mesh: &ReducedMesh, layered: bool, count: usize) -> Vec<f64> {
    let mut slice = vec![0.; count + 1];
    for i in 0..count {
        let half = (2 * i + 1) as f64 / (2. * (count * count) as f64);
        slice[i] += half;
        slice[i + 1] += half;
    }
    if mesh.nodes().len() != 2 * (count + 1) {
        return slice;
    }
    if !layered {
        for w in &mut slice {
            *w *= 0.5;
        }
        slice.extend_from_within(..);
        return slice;
    }
    let mut weights = vec![0.; mesh.nodes().len()];
    for (j, &w) in slice.iter().enumerate() {
        weights[j] = w / 6.;
        weights[count + 1 + j] = w / 6.;
    }
    for i in 0..count {
        let right = slice[i + 1] * (2. / 3.);
        if i == 0 {
            let left = slice[0] * (2. / 3.);
            weights.extend([0., right, 0., left]);
        } else {
            weights.extend([0., right, 0.]);
        }
    }
    weights
}

pub(super) fn run(
    runner: &Runner<'_>,
    folder: &Path,
    mut evidence: CaseEvidence,
) -> Result<CaseEvidence, SolveError> {
    let input: Rectangle = read_json(&folder.join("mesh.json"))?;
    let Rectangle {
        length_m,
        width_m,
        thickness_m,
        divisions,
        linearly_increasing,
    } = input;
    if !(1..=10000).contains(&divisions)
        || [length_m, width_m, thickness_m]
            .iter()
            .any(|&v| !v.is_finite() || v <= 0.)
    {
        return Err(SolveError::InvalidMesh(
            "Use 1 to 10000 divisions and positive rectangular dimensions.".into(),
        ));
    }
    let make_regions = |mesh: &ReducedMesh, base: Vec<usize>, tip: Vec<usize>| {
        let mut regions = BTreeMap::from([("x_min".into(), base), ("x_max".into(), tip)]);
        if linearly_increasing {
            regions.insert("graded".into(), (0..mesh.nodes().len()).collect());
        }
        regions
    };
    let solve = |mesh: &ReducedMesh,
                 case: &GeneralCase,
                 regions: &BTreeMap<String, Vec<usize>>,
                 count: usize| {
        let weights = linearly_increasing
            .then(|| graded_weights(mesh, !case.bodies()[0].plies.is_empty(), count));
        let deck = mesh.weighted_deck(case, regions, weights.as_deref())?;
        runner.engine.docker()?.solve_section_input(
            mesh,
            deck,
            &std::env::temp_dir(),
            SolveGrant::default().limits(runner.wall_time),
            runner.token,
        )
    };
    let document = read_document(&folder.join("case.json"))?;
    let prepare = || {
        let case = GeneralCase::parse(&document)?;
        if case.bodies().iter().any(|b| !b.plies.is_empty())
            != (runner.capability.id == "layered-composites")
        {
            return Err(SolveError::InvalidCase(
                "Match the reference folder to the ply stack.".into(),
            ));
        }
        let section = case
            .bodies()
            .first()
            .and_then(|body| body.section)
            .ok_or_else(|| SolveError::InvalidCase("Specify a section.".into()))?;
        let (mesh, base, tip) =
            rectangular_mesh(section, length_m, width_m, thickness_m, divisions);
        let regions = make_regions(&mesh, base, tip);
        mesh.static_deck(&case, &regions)?;
        Ok::<_, SolveError>((case, mesh, regions))
    };
    if folder.join("mistake.json").is_file() {
        let seed: super::run::Mistake = read_json(&folder.join("mistake.json"))?;
        let outcome = prepare();
        let found = seed.flagged_by == "refusal"
            && matches!(
                outcome,
                Err(SolveError::InvalidCase(_) | SolveError::Case(_))
            );
        evidence.outcome = CaseOutcome::Mistake {
            mistake: seed.mistake,
            flagged_by: seed.flagged_by,
            found,
            detail: outcome.err().map(|e| e.to_string()).unwrap_or_default(),
        };
        return Ok(evidence);
    }
    let (case, mesh, regions) = prepare()?;
    let reference: Reference = read_json(&folder.join("reference.json"))?;
    let axis = match reference.quantity.as_str() {
        "mean_extension_m" => 0,
        "mean_tip_z_m" => 2,
        _ => {
            return Err(SolveError::InvalidCase(
                "Measure axial extension or vertical tip motion.".into(),
            ));
        }
    };
    if reference.unit != "m" {
        return Err(SolveError::InvalidCase(
            "Measure mean_extension_m in metres.".into(),
        ));
    }
    evidence.set = reference.set;
    let result = solve(&mesh, &case, &regions, divisions)?;
    let tip = &regions["x_max"];
    let value = tip
        .iter()
        .map(|&id| result.translations_m[id][axis])
        .sum::<f64>()
        / tip.len() as f64;
    let applied = case.steps()[0]
        .conditions
        .iter()
        .filter_map(|c| match c.kind {
            ConditionKind::SurfaceForce { force_n } => Some(force_n[axis]),
            _ => None,
        })
        .sum::<f64>();
    let mut fixed = regions["x_min"].clone();
    if let ReducedMesh::Shell { quads, .. } = &mesh
        && !case.bodies()[0].plies.is_empty()
    {
        let mut seen = std::collections::BTreeSet::new();
        let corners = fixed.clone();
        for &[a, b, c, d] in quads {
            for (i, j) in [(a, b), (b, c), (c, d), (d, a)] {
                let mid = mesh.nodes().len() + seen.len();
                if seen.insert((i.min(j), i.max(j))) && corners.contains(&i) && corners.contains(&j)
                {
                    fixed.push(mid)
                }
            }
        }
    }
    let direct_fixed = if linearly_increasing {
        let weights = graded_weights(&mesh, !case.bodies()[0].plies.is_empty(), divisions);
        case.steps()[0]
            .conditions
            .iter()
            .filter_map(|c| match (&c.target, c.kind) {
                (Target::Region(name), ConditionKind::SurfaceForce { force_n })
                    if name.to_string() == "graded" =>
                {
                    Some(
                        fixed
                            .iter()
                            .filter_map(|&id| weights.get(id).copied())
                            .sum::<f64>()
                            * force_n[axis],
                    )
                }
                _ => None,
            })
            .sum::<f64>()
    } else {
        0.
    };
    let support = fixed.iter().map(|&i| result.forces_n[i][axis]).sum::<f64>();
    let mut failures = vec![];
    if (support + applied - direct_fixed).abs() > 0.001 * applied.abs().max(1.) {
        failures.push("sections.support-reaction".into())
    }
    evidence.conditions = Some(Conditions {
        setting: BTreeMap::from([(
            "section".into(),
            match case.bodies()[0].section {
                Some(Section::Shell { .. }) => "shell",
                Some(Section::Beam { .. }) => "beam",
                Some(Section::Truss { .. }) => "truss",
                Some(Section::Membrane { .. }) => "membrane",
                None => unreachable!(),
            }
            .into(),
        )]),
        features: BTreeMap::new(),
        parameters: BTreeMap::from([(
            "length".into(),
            Parameter {
                value: length_m,
                unit: "m".into(),
                covered: Covered::Between,
            },
        )]),
        not_comparable: None,
    });
    let study_path = folder.join("mesh-study.json");
    let mesh_study = if study_path.is_file() {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Plan {
            quantity: String,
            against: isogaze_verify::StudyBasis,
            expected_order: f64,
            order_tolerance: f64,
            divisions: [usize; 3],
        }
        let plan: Plan = read_json(&study_path)?;
        if plan.quantity != reference.quantity
            || plan.divisions[2] != divisions
            || !plan.divisions.windows(2).all(|v| v[0] > 0 && v[0] < v[1])
        {
            return Err(SolveError::InvalidCase("Refine the same extension case through three increasing division counts ending on the reference mesh.".into()));
        }
        let mut points = vec![];
        for count in plan.divisions {
            let measured = if count == divisions {
                value
            } else {
                let (coarse, base, tip) = rectangular_mesh(
                    case.bodies()[0].section.unwrap(),
                    length_m,
                    width_m,
                    thickness_m,
                    count,
                );
                let selections = make_regions(&coarse, base, tip.clone());
                let solution = solve(&coarse, &case, &selections, count)?;
                tip.iter()
                    .map(|&i| solution.translations_m[i][axis])
                    .sum::<f64>()
                    / tip.len() as f64
            };
            points.push(isogaze_verify::StudyPoint {
                size: length_m / count as f64,
                measured,
            });
        }
        Some(Box::new(isogaze_verify::MeshStudy {
            quantity: plan.quantity,
            measure: None,
            against: plan.against,
            reference: Some(reference.value),
            expected_order: plan.expected_order,
            order_tolerance: plan.order_tolerance,
            points,
        }))
    } else {
        None
    };
    evidence.outcome = CaseOutcome::Reference {
        comparisons: vec![Comparison {
            reference,
            measure: None,
            measured: Some(value),
        }],
        failures,
        mesh_study,
        time_study: None,
    };
    Ok(evidence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graded_layered_weights_use_vertical_simpson_slices_and_match_fixed_share() {
        let section = Section::Shell {
            thickness_m: 0.01,
            offset: 0.,
        };
        let count = 4;
        let (mesh, base, tip) = rectangular_mesh(section, 1.0, 0.1, 0.01, count);
        let weights = graded_weights(&mesh, true, count);
        assert_eq!(weights.len(), 5 * count + 3);
        assert!(weights.iter().all(|&w| w >= 0.));
        assert!((weights.iter().sum::<f64>() - 1.).abs() < 1e-12);
        let fixed_mid = mesh.nodes().len() + 3;
        let fixed_share = weights[base[0]] + weights[base[1]] + weights[fixed_mid];
        let expected_first_slice = 1. / (2. * (count * count) as f64);
        assert!((fixed_share - expected_first_slice).abs() < 1e-12);
        assert!((weights[base[0]] - expected_first_slice / 6.).abs() < 1e-12);
        assert!((weights[base[1]] - expected_first_slice / 6.).abs() < 1e-12);
        assert!((weights[fixed_mid] - expected_first_slice * 4. / 6.).abs() < 1e-12);
        assert_eq!(weights[mesh.nodes().len()], 0.);
        assert_eq!(weights[mesh.nodes().len() + 2], 0.);
        assert_eq!(tip, vec![count, 2 * count + 1]);
    }
}
