use isogaze_core::operators::balance::{PatchMassBalance, patch_mass_balance, sum_nodal_forces};
use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, ResultKind, VerificationInputs, check_outcome, measurement,
    unsupported_result, within_tolerance,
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
}

pub fn cfd_conservation(inputs: &VerificationInputs, limits: &BalanceTolerance) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };
    let fluxes = inputs
        .patch_fluxes
        .iter()
        .map(|patch| patch.outward_mass_flow_kg_s.unwrap_or(f64::NAN));
    let Some(PatchMassBalance {
        inward,
        outward,
        net_outward: net,
    }) = patch_mass_balance(fluxes)
    else {
        return check_outcome(
            false,
            "",
            "Boundary mass flow is missing or invalid.",
            Vec::new(),
        );
    };
    let pass = within_tolerance(
        net.abs(),
        inward.max(outward),
        limits.absolute,
        limits.relative,
    );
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
    let (Some(reaction), Some(load)) = (
        sum_nodal_forces(inputs.reactions.iter().map(|force| force.force_n)),
        sum_nodal_forces(inputs.applied_loads.iter().map(|force| force.force_n)),
    ) else {
        return check_outcome(
            false,
            "",
            "Nodal forces are missing or invalid.",
            Vec::new(),
        );
    };
    let net = std::array::from_fn(|axis| reaction[axis] + load[axis]);
    let error = norm(net);
    let scale = norm(reaction).max(norm(load));
    let pass = within_tolerance(error, scale, limits.absolute, limits.relative);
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

fn norm([x, y, z]: [f64; 3]) -> f64 {
    x.hypot(y).hypot(z)
}
