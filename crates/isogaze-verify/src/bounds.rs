use serde::{Deserialize, Serialize};

use crate::{
    CheckDefinition, CheckOutcome, FieldAssociation, FieldQuantity, ResultField, ResultKind,
    Verdict, VerificationInputs, check_outcome, measurement, unsupported_result,
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CfdBounds {
    pub absolute_pressure_max_pa: Option<f64>,
    pub temperature_max_k: Option<f64>,
    pub velocity_max_m_s: Option<f64>,
}

impl CfdBounds {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "cfd.physical-bounds",
            version: 1,
            applies_to: ResultKind::SimpleFoamLaminarDuct,
            method: "Check finite absolute pressure, temperature and velocity against their applicable physical bounds.",
            thresholds: self,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FeaBounds {
    pub maximum_displacement_ratio: f64,
}

impl FeaBounds {
    pub fn definition(&self) -> CheckDefinition<&Self> {
        CheckDefinition {
            id: "fea.physical-bounds",
            version: 1,
            applies_to: ResultKind::CalculixLinearCantilever,
            method: "Check finite stress components and bound the maximum displacement norm relative to beam length.",
            thresholds: self,
        }
    }
}

pub fn cfd_bounds(inputs: &VerificationInputs, limits: &CfdBounds) -> CheckOutcome {
    let VerificationInputs::SimpleFoamLaminarDuct(inputs) = inputs else {
        return unsupported_result();
    };
    let mut pass = true;
    let mut evidence = Vec::new();
    for (quantity, name, unit, limit) in [
        (
            FieldQuantity::AbsolutePressure,
            "absolute_pressure",
            "Pa",
            limits.absolute_pressure_max_pa,
        ),
        (
            FieldQuantity::Temperature,
            "temperature",
            "K",
            limits.temperature_max_k,
        ),
    ] {
        let mut fields = inputs
            .fields
            .iter()
            .filter(|field| field.quantity == quantity)
            .peekable();
        if fields.peek().is_none() && limit.is_none() {
            continue;
        }
        let bounds = fields.try_fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), field| {
            if !valid_field(field, unit, &[1]) {
                return None;
            }
            field
                .values
                .iter()
                .try_fold((min, max), |(min, max), &value| {
                    let value = value.filter(|value| value.is_finite())?;
                    Some((min.min(value), max.max(value)))
                })
        });
        let (min, max) = bounds.unwrap_or((f64::NAN, f64::NAN));
        pass &= min.is_finite()
            && min > 0.0
            && limit.is_none_or(|limit| limit.is_finite() && max <= limit);
        evidence.push(measurement(&format!("{name}.minimum"), unit, min));
        evidence.push(measurement(&format!("{name}.maximum"), unit, max));
    }
    if let Some(limit) = limits.velocity_max_m_s {
        let speed = maximum_field(&inputs.fields, FieldQuantity::Velocity, |field| {
            maximum_vector_norm(field, "m/s")
        });
        pass &= speed.is_finite() && limit.is_finite() && speed <= limit;
        evidence.push(measurement("maximum_speed", "m/s", speed));
    }
    if evidence.is_empty() {
        return CheckOutcome {
            verdict: Verdict::NotApplicable,
            reason: "No absolute pressure, temperature or required velocity bounds apply.".into(),
            evidence,
        };
    }
    check_outcome(
        pass,
        "Available physical fields meet the declared bounds.",
        "A physical field is missing, invalid, or outside the declared bounds.",
        evidence,
    )
}

pub fn fea_bounds(inputs: &VerificationInputs, limits: &FeaBounds) -> CheckOutcome {
    let VerificationInputs::CalculixLinearCantilever(inputs) = inputs else {
        return unsupported_result();
    };
    let displacement = maximum_field(&inputs.fields, FieldQuantity::Displacement, |field| {
        if field.association != FieldAssociation::Point {
            return None;
        }
        maximum_vector_norm(field, "m")
    });
    let stress = maximum_field(&inputs.fields, FieldQuantity::Stress, |field| {
        if !valid_field(field, "Pa", &[6, 9]) {
            return None;
        }
        field.values.iter().try_fold(0.0_f64, |max, &value| {
            let value = value.filter(|value| value.is_finite())?;
            Some(max.max(value.abs()))
        })
    });
    let ratio = displacement / inputs.beam_length_m;
    let pass = stress.is_finite()
        && inputs.beam_length_m.is_finite()
        && inputs.beam_length_m > 0.0
        && ratio.is_finite()
        && limits.maximum_displacement_ratio.is_finite()
        && (0.0..=limits.maximum_displacement_ratio).contains(&ratio);
    check_outcome(
        pass,
        "Stress is finite and displacement meets the declared limit.",
        "Required evidence or limits are invalid, or displacement exceeds the declared limit.",
        vec![
            measurement("maximum_displacement", "m", displacement),
            measurement("displacement_to_length", "1", ratio),
            measurement("maximum_absolute_stress_component", "Pa", stress),
        ],
    )
}

fn maximum_vector_norm(field: &ResultField, unit: &str) -> Option<f64> {
    if !valid_field(field, unit, &[3]) {
        return None;
    }
    field
        .values
        .chunks_exact(3)
        .try_fold(0.0_f64, |max, tuple| {
            let [Some(x), Some(y), Some(z)] = tuple else {
                return None;
            };
            let norm = x.hypot(*y).hypot(*z);
            norm.is_finite().then_some(max.max(norm))
        })
}

fn valid_field(field: &ResultField, unit: &str, allowed_components: &[usize]) -> bool {
    field.unit == unit
        && allowed_components.contains(&field.components)
        && !field.values.is_empty()
        && field.values.len().is_multiple_of(field.components)
}

fn maximum_field(
    fields: &[ResultField],
    quantity: FieldQuantity,
    maximum: impl Fn(&ResultField) -> Option<f64>,
) -> f64 {
    fields
        .iter()
        .filter(|field| field.quantity == quantity)
        .try_fold(f64::NEG_INFINITY, |max, field| {
            Some(max.max(maximum(field)?))
        })
        .unwrap_or(f64::NAN)
}
