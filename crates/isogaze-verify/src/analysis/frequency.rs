use crate::{CheckOutcome, ReportCheck, ReportError, Verdict, check_outcome, measurement};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FrequencyLimits {
    pub rigid_to_elastic_frequency: f64,
    pub mass_relative: f64,
    pub density_kg_m3: [f64; 2],
    pub midside_deviation: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModalMass {
    pub solver_kg: [f64; 3],
    pub mesh_kg: f64,
    pub beside_supports_kg: f64,
    pub captured_fraction: [f64; 3],
}

pub fn rigid_body_modes(
    frequencies_hz: &[f64],
    elastic_scale_hz: f64,
    expected: u32,
    limits: &FrequencyLimits,
) -> Result<ReportCheck, ReportError> {
    let threshold = limits.rigid_to_elastic_frequency * elastic_scale_hz;
    let found = frequencies_hz
        .iter()
        .filter(|frequency| frequency.abs() < threshold)
        .count();
    ReportCheck::new(
        "frequency.rigid-body-modes",
        1,
        "Count the modes far below the lowest frequency that the material and the size of the model allow, and compare the count with the free motions that the case declares.",
        limits.rigid_to_elastic_frequency,
        check_outcome(
            found == expected as usize && threshold.is_finite(),
            "The model has exactly the free motions that the case declares.",
            &format!(
                "{found} modes are free motions of the whole body, and the case declares {expected}. A support is missing or too many modes were declared."
            ),
            vec![
                measurement("rigid_body_modes", "1", found as f64),
                measurement("declared_rigid_body_modes", "1", f64::from(expected)),
                measurement("rigid_body_threshold", "Hz", threshold),
            ],
        ),
    )
}

pub fn effective_mass(
    mass: ModalMass,
    densities_kg_m3: &[f64],
    limits: &FrequencyLimits,
) -> Result<ReportCheck, ReportError> {
    let allowed = limits.mass_relative * mass.mesh_kg;
    let least_kg = mass.mesh_kg - mass.beside_supports_kg - allowed;
    let agrees = mass
        .solver_kg
        .iter()
        .all(|&solver| solver >= least_kg && solver <= mass.mesh_kg + allowed);
    let [least, most] = limits.density_kg_m3;
    let unusual = densities_kg_m3
        .iter()
        .find(|&&density| !(least..=most).contains(&density));
    let failed = match unusual {
        Some(density) => format!(
            "A density of {density:.3e} kg/m³ is outside the range of solids, {least} to {most} kg/m³. The unit is probably wrong."
        ),
        None => "The mass of the solver differs from density times volume of the mesh.".into(),
    };
    let mut evidence = vec![
        measurement("mesh_mass", "kg", mass.mesh_kg),
        measurement("mass_beside_supports", "kg", mass.beside_supports_kg),
    ];
    for (index, axis) in ["x", "y", "z"].into_iter().enumerate() {
        evidence.push(measurement(
            &format!("solver_mass_{axis}"),
            "kg",
            mass.solver_kg[index],
        ));
        evidence.push(measurement(
            &format!("captured_mass_fraction_{axis}"),
            "1",
            mass.captured_fraction[index],
        ));
    }
    ReportCheck::new(
        "frequency.effective-mass",
        1,
        "Compare the moving mass of the solver with density times volume of the mesh, and require densities of real solids. The solver leaves out the mass on held nodes, so it may be lower by at most the mass of the elements beside the supports.",
        (limits.mass_relative, limits.density_kg_m3),
        check_outcome(
            unusual.is_none() && agrees,
            "The mass agrees with the mesh and the densities are those of solids.",
            &failed,
            evidence,
        ),
    )
}

pub fn enough_modes(
    highest_hz: f64,
    covers_up_to_hz: Option<f64>,
) -> Result<ReportCheck, ReportError> {
    let outcome = match covers_up_to_hz {
        None => CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The case does not say up to which frequency it needs every mode.".into(),
            evidence: vec![measurement("highest_frequency", "Hz", highest_hz)],
        },
        Some(needed) => check_outcome(
            highest_hz >= needed,
            "The modes reach beyond the needed frequency.",
            "The highest mode is below the needed frequency, so modes are missing. Ask for more modes.",
            vec![
                measurement("highest_frequency", "Hz", highest_hz),
                measurement("needed_frequency", "Hz", needed),
            ],
        ),
    };
    ReportCheck::new(
        "frequency.enough-modes",
        1,
        "Compare the highest computed frequency with the frequency that the case must cover.",
        (),
        outcome,
    )
}

pub fn mode_resolution(
    midside_deviation: &[f64],
    limits: &FrequencyLimits,
) -> Result<ReportCheck, ReportError> {
    let worst = midside_deviation
        .iter()
        .copied()
        .fold(0., |a: f64, b| if b.is_nan() { b } else { a.max(b) });
    let coarse: Vec<_> = midside_deviation
        .iter()
        .enumerate()
        .filter(|(_, deviation)| deviation.is_nan() || **deviation > limits.midside_deviation)
        .map(|(mode, _)| (mode + 1).to_string())
        .collect();
    ReportCheck::new(
        "frequency.mesh-resolution",
        1,
        "For each mode, measure how far the middle node of an element edge moves away from the straight line between its corner nodes, relative to the largest movement. A half wave on two quadratic elements gives 0.29.",
        limits.midside_deviation,
        check_outcome(
            coarse.is_empty() && !midside_deviation.is_empty(),
            "The mesh has at least two elements for each half wave of every mode.",
            &format!(
                "The mesh is too coarse for mode {}. Use smaller elements or ask for fewer modes.",
                coarse.join(", ")
            ),
            vec![measurement("largest_midside_deviation", "1", worst)],
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: FrequencyLimits = FrequencyLimits {
        rigid_to_elastic_frequency: 1e-5,
        mass_relative: 1e-3,
        density_kg_m3: [10., 23_000.],
        midside_deviation: 0.3,
    };

    fn verdict(check: Result<ReportCheck, ReportError>) -> Verdict {
        check.unwrap().outcome.verdict
    }

    #[test]
    fn free_motions_must_match_the_declared_number() {
        let free = [0., 0., 0., 0., 0., 0., 211.6];
        assert_eq!(
            verdict(rigid_body_modes(&free, 5172., 6, &LIMITS)),
            Verdict::Pass
        );
        assert_eq!(
            verdict(rigid_body_modes(&free, 5172., 0, &LIMITS)),
            Verdict::Fail
        );
        assert_eq!(
            verdict(rigid_body_modes(&[33.5], 5172., 1, &LIMITS)),
            Verdict::Fail
        );
    }

    #[test]
    fn a_wrong_mass_or_density_is_flagged() {
        let check = |solver: f64, density: f64| {
            let mass = ModalMass {
                solver_kg: [solver; 3],
                mesh_kg: 113.04,
                beside_supports_kg: 5.65,
                captured_fraction: [0.9; 3],
            };
            verdict(effective_mass(mass, &[density], &LIMITS))
        };
        assert_eq!(check(112.2, 7850.), Verdict::Pass);
        assert_eq!(check(114., 7850.), Verdict::Fail);
        assert_eq!(check(100., 7850.), Verdict::Fail);
        assert_eq!(check(f64::NAN, 7850.), Verdict::Fail);
        assert_eq!(check(113.04, 7.85e-9), Verdict::Fail);
        assert_eq!(check(113.04, 7.85e6), Verdict::Fail);
    }

    #[test]
    fn too_few_modes_and_coarse_meshes_are_flagged() {
        assert_eq!(verdict(enough_modes(500., Some(400.))), Verdict::Pass);
        assert_eq!(verdict(enough_modes(500., Some(600.))), Verdict::Fail);
        assert_eq!(verdict(enough_modes(500., None)), Verdict::NotApplicable);
        assert_eq!(verdict(mode_resolution(&[0.05], &LIMITS)), Verdict::Pass);
        assert_eq!(
            verdict(mode_resolution(&[0.05, 0.9], &LIMITS)),
            Verdict::Fail
        );
        assert_eq!(
            verdict(mode_resolution(&[f64::NAN], &LIMITS)),
            Verdict::Fail
        );
    }
}
