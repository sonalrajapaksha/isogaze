use std::collections::BTreeMap;

use crate::{
    CheckDefinition, CheckOutcome, Evidence, PatchCondition, ResultKind, VerificationInputs,
    check_outcome, measurement, unsupported_result,
};

pub fn cfd_boundary_definition() -> CheckDefinition<()> {
    CheckDefinition {
        id: "cfd.boundary-consistency",
        version: 1,
        applies_to: ResultKind::SimpleFoamLaminarDuct,
        method: "Require a one-to-one match of boundary patch names and field condition types.",
        thresholds: (),
    }
}

pub fn fea_boundary_definition() -> CheckDefinition<()> {
    CheckDefinition {
        id: "fea.boundary-consistency",
        version: 1,
        applies_to: ResultKind::CalculixLinearCantilever,
        method: "Require nonempty load and constraint regions with all rigid body modes constrained.",
        thresholds: (),
    }
}

pub fn cfd_boundary_consistency(inputs: &VerificationInputs) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };
    let expected = patch_map(inputs.expected_patches.iter());
    let observed = patch_map(inputs.patch_fluxes.iter().map(|flux| &flux.patch));
    let mut issues = Vec::new();
    if expected.is_empty()
        || expected.len() != inputs.expected_patches.len()
        || observed.len() != inputs.patch_fluxes.len()
    {
        issues.push(
            "Patch lists are empty or contain unnamed, duplicate, or incomplete entries.".into(),
        );
    }
    for (name, condition) in &expected {
        match observed.get(name) {
            None => issues.push(format!("Missing patch {name}.")),
            Some(observed) if observed != condition => {
                issues.push(format!("Conditions differ on patch {name}."));
            }
            Some(_) => {}
        }
    }
    for name in observed.keys().filter(|name| !expected.contains_key(*name)) {
        issues.push(format!("Unexpected patch {name}."));
    }
    check_outcome(
        issues.is_empty(),
        "Observed patch names and field conditions match the case.",
        &issues.join(" "),
        vec![
            measurement(
                "expected_patch_count",
                "1",
                inputs.expected_patches.len() as f64,
            ),
            measurement(
                "observed_patch_count",
                "1",
                inputs.patch_fluxes.len() as f64,
            ),
        ],
    )
}

pub fn fea_boundary_consistency(inputs: &VerificationInputs) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    let mut evidence = Vec::new();
    let mut issues = Vec::new();
    for (kind, regions) in [
        ("load", &inputs.load_regions),
        ("constraint", &inputs.constraint_regions),
    ] {
        if regions.is_empty() {
            issues.push(format!("No {kind} regions were supplied."));
        }
        for region in regions {
            if region.name.trim().is_empty() || region.node_count == 0 {
                issues.push(format!("Unresolved {kind} region {:?}.", region.name));
            }
            evidence.push(measurement(
                &format!("{kind}_nodes.{}", region.name),
                "1",
                region.node_count as f64,
            ));
        }
    }
    if inputs.rigid_body_modes_constrained != Some(true) {
        issues.push("Rigid body constraint coverage could not be confirmed.".into());
    }
    evidence.push(Evidence {
        quantity: "rigid_body_modes_constrained".into(),
        unit: "1".into(),
        value: inputs
            .rigid_body_modes_constrained
            .map(|value| f64::from(u8::from(value))),
    });
    check_outcome(
        issues.is_empty(),
        "Load and constraint regions resolve and rigid body modes are constrained.",
        &issues.join(" "),
        evidence,
    )
}

fn patch_map<'a>(
    patches: impl Iterator<Item = &'a PatchCondition>,
) -> BTreeMap<&'a str, &'a BTreeMap<String, String>> {
    patches
        .filter(|patch| {
            !patch.name.trim().is_empty()
                && !patch.conditions.is_empty()
                && patch.conditions.iter().all(|(field, condition)| {
                    !field.trim().is_empty() && !condition.trim().is_empty()
                })
        })
        .map(|patch| (patch.name.as_str(), &patch.conditions))
        .collect()
}
