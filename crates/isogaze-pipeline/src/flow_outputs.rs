use crate::{
    CaseError, GeneralCase, Patch, RegionName, SolveError, general::Quantity,
    general_evidence::OutputValue,
};
use std::collections::BTreeMap;

pub(crate) fn require(
    case: &GeneralCase,
    has_region: impl Fn(&RegionName) -> bool,
) -> Result<(), CaseError> {
    for output in case.outputs() {
        let regions = match &output.quantity {
            Quantity::VolumeFlow { region } => vec![region],
            Quantity::PressureDrop { from, to } => vec![from, to],
            quantity => {
                return Err(CaseError::UnsupportedAnalysis(format!(
                    "the output {} in general laminar flow",
                    quantity.unit()
                )));
            }
        };
        if let Some(region) = regions.into_iter().find(|region| !has_region(region)) {
            return Err(CaseError::UnknownRegion {
                region: region.to_string(),
            });
        }
    }
    Ok(())
}

pub(crate) fn read(
    case: &GeneralCase,
    patches: &[Patch],
    whole_to_modelled: f64,
) -> Result<BTreeMap<String, OutputValue>, SolveError> {
    let patch = |region: &RegionName| {
        patches
            .iter()
            .find(|patch| patch.name == region.as_str())
            .ok_or_else(|| SolveError::Failed(format!("OpenFOAM did not record patch {region}")))
    };
    case.outputs()
        .iter()
        .map(|output| {
            let value = match &output.quantity {
                Quantity::VolumeFlow { region } => patch(region)?
                    .outward_flow_m3_s
                    .map(|flow| flow * whole_to_modelled),
                Quantity::PressureDrop { from, to } => patch(from)?
                    .mean_pressure_pa
                    .zip(patch(to)?.mean_pressure_pa)
                    .map(|(entry, exit)| entry - exit),
                _ => unreachable!("the flow outputs are checked before the solve"),
            }
            .ok_or_else(|| {
                SolveError::Failed(format!("missing OpenFOAM output {}", output.name))
            })?;
            Ok((
                output.name.to_string(),
                OutputValue {
                    unit: output.quantity.unit().into(),
                    value,
                    relative_accuracy: output.relative_accuracy,
                },
            ))
        })
        .collect()
}
