use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, Evidence, NodalForce, ResultKind, VerificationInputs,
    check_outcome, unsupported_result,
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BalanceTolerance {
    pub absolute: f64,
    pub relative: f64,
}

impl BalanceTolerance {
    pub fn cfd_definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "cfd.mass-balance",
            version: 1,
            applies_to: ResultKind::SimpleFoamLaminarDuct,
            method: "Sum signed mass flow over every patch and compare the imbalance against the larger of inward and outward totals.",
            thresholds: self,
        }
    }

    pub fn fea_definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "fea.force-balance",
            version: 1,
            applies_to: ResultKind::CalculixLinearCantilever,
            method: "Sum nodal force vectors and compare the norm of the net force with the larger of reaction and load norms.",
            thresholds: self,
        }
    }

    fn accepts(&self, error: f64, scale: f64) -> bool {
        let limit = self.absolute + self.relative * scale;
        self.absolute >= 0.0
            && self.relative >= 0.0
            && scale.is_finite()
            && error.is_finite()
            && limit.is_finite()
            && error <= limit
    }
}

pub fn cfd_conservation(inputs: &VerificationInputs, limits: &BalanceTolerance) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };
    let fluxes = inputs
        .patch_fluxes
        .iter()
        .map(|patch| patch.outward_mass_flow_kg_s.unwrap_or(f64::NAN));
    let inward = compensated_sum(fluxes.clone().filter(|rate| *rate < 0.0).map(f64::abs));
    let outward = compensated_sum(fluxes.clone().filter(|rate| *rate > 0.0));
    let net = compensated_sum(fluxes);
    let pass = !inputs.patch_fluxes.is_empty()
        && inward.is_finite()
        && outward.is_finite()
        && limits.accepts(net.abs(), inward.max(outward));
    check_outcome(
        pass,
        "Signed boundary mass flow is balanced.",
        "Mass flow is missing, invalid, or outside the declared balance tolerance.",
        vec![
            measurement("inward_mass_flow", "kg/s", inward),
            measurement("outward_mass_flow", "kg/s", outward),
            measurement("net_outward_mass_flow", "kg/s", net),
        ],
    )
}

pub fn fea_conservation(inputs: &VerificationInputs, limits: &BalanceTolerance) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    let reaction = sum_forces(&inputs.reactions);
    let load = sum_forces(&inputs.applied_loads);
    let net = std::array::from_fn(|axis| reaction[axis] + load[axis]);
    let error = norm(net);
    let scale = norm(reaction).max(norm(load));
    let pass = !inputs.reactions.is_empty()
        && !inputs.applied_loads.is_empty()
        && limits.accepts(error, scale);
    let mut evidence = vec![measurement("net_force_norm", "N", error)];
    for (axis, label) in ["x", "y", "z"].into_iter().enumerate() {
        evidence.push(measurement(
            &format!("reaction.{label}"),
            "N",
            reaction[axis],
        ));
        evidence.push(measurement(
            &format!("applied_load.{label}"),
            "N",
            load[axis],
        ));
        evidence.push(measurement(&format!("net_force.{label}"), "N", net[axis]));
    }
    check_outcome(
        pass,
        "Reaction and applied force vectors balance.",
        "Force contributions are missing, invalid, or outside the declared balance tolerance.",
        evidence,
    )
}

fn measurement(quantity: &str, unit: &str, value: f64) -> Evidence {
    Evidence {
        quantity: quantity.into(),
        unit: unit.into(),
        value: value.is_finite().then_some(value),
    }
}

fn norm([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}

fn sum_forces(forces: &[NodalForce]) -> [f64; 3] {
    std::array::from_fn(|axis| compensated_sum(forces.iter().map(|force| force.force_n[axis])))
}

fn compensated_sum(values: impl Iterator<Item = f64>) -> f64 {
    let mut sum: f64 = 0.0;
    let mut correction = 0.0;
    for value in values {
        let next = sum + value;
        correction += if sum.abs() >= value.abs() {
            (sum - next) + value
        } else {
            (value - next) + sum
        };
        sum = next;
    }
    sum + correction
}
