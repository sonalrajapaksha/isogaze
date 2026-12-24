use crate::{
    CheckOutcome, FeaMeshLimits, FeaMeshQuality, ReportCheck, ReportError, Verdict, check_outcome,
    measurement, resultant,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct NonlinearLimits {
    pub force_balance_relative: f64,
    pub bend_within_element: f64,
    pub elastic_strain: f64,
    pub small_theory_displacement_to_size: f64,
    pub small_theory_plastic_strain: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct StepBalance {
    pub applied_n: [f64; 3],
    pub reaction_n: [f64; 3],
    pub scale_n: f64,
}

impl StepBalance {
    fn net(&self) -> f64 {
        resultant(std::array::from_fn(|axis| {
            self.applied_n[axis] + self.reaction_n[axis]
        }))
    }
}

fn largest_or_nan(values: impl Iterator<Item = f64>) -> f64 {
    values.fold(0., |largest, value| {
        if largest.is_nan() || value.is_nan() {
            f64::NAN
        } else {
            largest.max(value)
        }
    })
}

pub fn step_force_balance(
    steps: &[StepBalance],
    limits: &NonlinearLimits,
) -> Result<ReportCheck, ReportError> {
    let largest = largest_or_nan(steps.iter().map(|step| step.scale_n));
    let allowed = limits.force_balance_relative * largest;
    let net = largest_or_nan(steps.iter().map(StepBalance::net));
    ReportCheck::new(
        "nonlinear.force-balance",
        1,
        "At the end of each step, add the applied forces on the deformed shape and the support reactions. Compare the largest sum with a fraction of the largest force involved.",
        limits.force_balance_relative,
        check_outcome(
            !steps.is_empty() && net.is_finite() && net <= allowed,
            "The applied forces and the reactions balance at the end of each step.",
            "The applied forces and the reactions do not balance.",
            vec![
                measurement("net_force", "N", net),
                measurement("allowed_net_force", "N", allowed),
            ],
        ),
    )
}

pub fn element_distortion(
    deformed: Option<FeaMeshQuality>,
    limits: &FeaMeshLimits,
) -> Result<ReportCheck, ReportError> {
    let is_good = deformed.is_some_and(|quality| limits.failures(&quality).is_empty());
    ReportCheck::new(
        "nonlinear.element-distortion",
        1,
        "Apply the limits of the mesh check to the elements in their deformed shape.",
        limits,
        check_outcome(
            is_good,
            "The deformed elements keep a good shape.",
            "The load distorts the elements so much that the result is not reliable. Use a finer mesh where the deformation is largest.",
            deformed.map_or(Vec::new(), |quality| {
                vec![
                    measurement(
                        "minimum_scaled_jacobian",
                        "1",
                        quality.minimum_scaled_jacobian,
                    ),
                    measurement("maximum_aspect_ratio", "1", quality.maximum_aspect_ratio),
                    measurement("maximum_distortion", "1", quality.maximum_distortion),
                ]
            }),
        ),
    )
}

pub fn bend_within_element(
    found: f64,
    limits: &NonlinearLimits,
) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "nonlinear.mesh-resolution",
        1,
        "Measure how far the load moves the middle of each element edge away from the line between its ends, as a fraction of the edge length.",
        limits.bend_within_element,
        check_outcome(
            found.is_finite() && found <= limits.bend_within_element,
            "Each element follows only a small part of the bending.",
            "One element has to follow too much of the bending. Use more elements along the bent part.",
            vec![measurement("largest_bend_within_element", "1", found)],
        ),
    )
}

pub fn elastic_strain(found: f64, limits: &NonlinearLimits) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "large-displacement.small-strain",
        1,
        "Divide the largest von Mises stress of each material by its Young's modulus. A linear elastic law holds only for a small strain, also when the displacement is large.",
        limits.elastic_strain,
        check_outcome(
            found.is_finite() && found <= limits.elastic_strain,
            "The strain is small enough for a linear elastic material.",
            "The strain is too large for a linear elastic material. A metal would yield long before.",
            vec![measurement("largest_elastic_strain", "1", found)],
        ),
    )
}

#[derive(Debug, Clone, Copy)]
pub struct StrainRange {
    pub reached: f64,
    pub measured_up_to: Option<f64>,
}

pub fn strain_within_curve(bodies: &[StrainRange]) -> Result<ReportCheck, ReportError> {
    let known: Vec<(f64, f64)> = bodies
        .iter()
        .filter_map(|body| Some((body.reached, body.measured_up_to?)))
        .collect();
    let worst = known
        .iter()
        .copied()
        .max_by(|a, b| (a.0 - a.1).total_cmp(&(b.0 - b.1)));
    let outcome = match worst {
        None => CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The material has a constant yield stress and no measured range, so the reached strain cannot be compared with test data.".into(),
            evidence: bodies
                .iter()
                .map(|body| measurement("largest_plastic_strain", "1", body.reached))
                .collect(),
        },
        Some((reached, limit)) => check_outcome(
            known.iter().all(|(reached, limit)| reached <= limit),
            "The plastic strain stays inside the measured range of the material.",
            "The plastic strain goes beyond the last measured point of the material, so the solver used a constant stress that nobody measured.",
            vec![
                measurement("largest_plastic_strain", "1", reached),
                measurement("measured_up_to", "1", limit),
            ],
        ),
    };
    ReportCheck::new(
        "plasticity.strain-within-curve",
        1,
        "Compare the largest plastic strain of each body with the last point of its hardening curve and with the measured range of the material record.",
        (),
        outcome,
    )
}

pub fn small_theory(
    displacement_to_size: f64,
    plastic_strain: f64,
    is_small_theory: bool,
    limits: &NonlinearLimits,
) -> Result<ReportCheck, ReportError> {
    let evidence = vec![
        measurement("displacement_to_size", "1", displacement_to_size),
        measurement("largest_plastic_strain", "1", plastic_strain),
    ];
    let outcome = if is_small_theory {
        check_outcome(
            displacement_to_size <= limits.small_theory_displacement_to_size
                && plastic_strain <= limits.small_theory_plastic_strain,
            "The displacement and the strain are small enough for the small displacement theory.",
            "The displacement or the strain is too large for the small displacement theory. Set \"displacement\" to \"large\".",
            evidence,
        )
    } else {
        CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "The steps use the large displacement theory.".into(),
            evidence,
        }
    };
    ReportCheck::new(
        "plasticity.small-theory",
        1,
        "Compare the largest displacement with the size of the model, and the largest plastic strain with the limit of a theory that keeps the shape unchanged.",
        serde_json::json!({
            "displacement_to_size": limits.small_theory_displacement_to_size,
            "plastic_strain": limits.small_theory_plastic_strain,
        }),
        outcome,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: NonlinearLimits = NonlinearLimits {
        force_balance_relative: 1e-3,
        bend_within_element: 0.03,
        elastic_strain: 0.02,
        small_theory_displacement_to_size: 0.1,
        small_theory_plastic_strain: 0.05,
    };

    fn verdict(check: Result<ReportCheck, ReportError>) -> Verdict {
        check.unwrap().outcome.verdict
    }

    #[test]
    fn an_unbalanced_step_is_flagged_even_when_the_last_step_balances() {
        let step = |reaction: f64| StepBalance {
            applied_n: [0., 0., -100.],
            reaction_n: [0., 0., reaction],
            scale_n: 100.,
        };
        let balance = |steps: &[StepBalance]| verdict(step_force_balance(steps, &LIMITS));
        assert_eq!(balance(&[step(100.), step(100.)]), Verdict::Pass);
        assert_eq!(balance(&[step(99.), step(100.)]), Verdict::Fail);
        assert_eq!(balance(&[step(f64::NAN), step(100.)]), Verdict::Fail);
        assert_eq!(balance(&[]), Verdict::Fail);
    }

    #[test]
    fn strain_beyond_the_last_measured_point_is_flagged() {
        let range = |reached, measured_up_to| StrainRange {
            reached,
            measured_up_to,
        };
        let check = |bodies: &[StrainRange]| verdict(strain_within_curve(bodies));
        assert_eq!(check(&[range(0.01, Some(0.02))]), Verdict::Pass);
        assert_eq!(
            check(&[range(0.01, Some(0.5)), range(0.03, Some(0.02))]),
            Verdict::Fail
        );
        assert_eq!(check(&[range(f64::NAN, Some(0.02))]), Verdict::Fail);
        assert_eq!(check(&[range(0.3, None)]), Verdict::NotApplicable);
    }

    #[test]
    fn the_small_theory_is_flagged_where_it_does_not_hold() {
        let check = |ratio, strain, small| verdict(small_theory(ratio, strain, small, &LIMITS));
        assert_eq!(check(0.01, 0.01, true), Verdict::Pass);
        assert_eq!(check(0.2, 0.01, true), Verdict::Fail);
        assert_eq!(check(0.01, 0.06, true), Verdict::Fail);
        assert_eq!(check(0.01, f64::NAN, true), Verdict::Fail);
        assert_eq!(check(0.2, 0.06, false), Verdict::NotApplicable);
    }

    #[test]
    fn strong_bending_inside_one_element_and_large_elastic_strain_are_flagged() {
        assert_eq!(verdict(bend_within_element(0.01, &LIMITS)), Verdict::Pass);
        assert_eq!(verdict(bend_within_element(0.05, &LIMITS)), Verdict::Fail);
        assert_eq!(verdict(elastic_strain(0.005, &LIMITS)), Verdict::Pass);
        assert_eq!(verdict(elastic_strain(0.05, &LIMITS)), Verdict::Fail);
        assert_eq!(verdict(elastic_strain(f64::NAN, &LIMITS)), Verdict::Fail);
    }
}
