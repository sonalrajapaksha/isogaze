use isogaze_core::operators::balance::{PatchMassBalance, patch_mass_balance, sum_nodal_forces};
use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, ResultKind, VerificationInputs, check_outcome, measurement,
    resultant, unsupported_result, within_limit,
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MassBalanceTolerance {
    pub declared_inflow_kg_s: f64,
    pub relative: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ForceBalanceTolerance {
    pub relative: f64,
}

impl MassBalanceTolerance {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "cfd.mass-balance",
            version: 2,
            applies_to: ResultKind::SimpleFoamLaminarDuct,
            method: "Sum signed mass flow over every patch, then compare both the imbalance and the difference between the inward total and the declared inflow with a fraction of the declared inflow.",
            thresholds: self,
        }
    }
}

impl ForceBalanceTolerance {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "fea.force-balance",
            version: 2,
            applies_to: ResultKind::CalculixLinearCantilever,
            method: "Sum nodal force vectors and compare the norm of the net force with a fraction of the applied load norm.",
            thresholds: self,
        }
    }
}

pub fn cfd_conservation(
    inputs: &VerificationInputs,
    limits: &MassBalanceTolerance,
) -> CheckOutcome {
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
    let declared = limits.declared_inflow_kg_s;
    let allowed = limits.relative * declared;
    let shortfall = (inward - declared).abs();
    let pass = declared > 0.0
        && within_limit(Some(net.abs()), allowed)
        && within_limit(Some(shortfall), allowed);
    check_outcome(
        pass,
        "Boundary mass flow is balanced and enters at the declared rate.",
        "The mass imbalance, or the difference from the declared inflow, exceeds the limit.",
        vec![
            measurement("inward_mass_flow", "kg/s", inward),
            measurement("outward_mass_flow", "kg/s", outward),
            measurement("net_outward_mass_flow", "kg/s", net),
            measurement("declared_inflow", "kg/s", declared),
            measurement("allowed_mass_flow_error", "kg/s", allowed),
        ],
    )
}

pub fn fea_conservation(
    inputs: &VerificationInputs,
    limits: &ForceBalanceTolerance,
) -> CheckOutcome {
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
    let error = resultant(net);
    let allowed = limits.relative * resultant(load);
    let pass = within_limit(Some(error), allowed);
    let mut evidence = vec![
        measurement("net_force_norm", "N", error),
        measurement("allowed_net_force_norm", "N", allowed),
    ];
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
