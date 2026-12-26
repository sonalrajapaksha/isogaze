use super::{SolidModel, results::von_mises};
use crate::{
    CaseError,
    general::{Output, Place, Quantity, Statistic, StressComponent, VectorComponent},
    general_evidence::OutputValue,
    geometry::*,
};
use isogaze_verify::analysis::ExpectedValue;
use std::collections::BTreeMap;

const POINT_TOLERANCE: f64 = 1e-6;

pub(crate) fn vector_component(component: VectorComponent, vector: Vector) -> f64 {
    match component {
        VectorComponent::X => vector[0],
        VectorComponent::Y => vector[1],
        VectorComponent::Z => vector[2],
        VectorComponent::Magnitude => norm(vector),
    }
}

pub(crate) fn stress_component(component: StressComponent, stress: [f64; 6]) -> f64 {
    match component {
        StressComponent::Xx => stress[0],
        StressComponent::Yy => stress[1],
        StressComponent::Zz => stress[2],
        StressComponent::Xy => stress[3],
        StressComponent::Yz => stress[4],
        StressComponent::Zx => stress[5],
        StressComponent::VonMises => von_mises(stress),
    }
}

pub(crate) fn strain_component(component: StressComponent, strain: [f64; 6]) -> f64 {
    match component {
        StressComponent::Xx => strain[0],
        StressComponent::Yy => strain[1],
        StressComponent::Zz => strain[2],
        StressComponent::Xy => strain[3],
        StressComponent::Yz => strain[4],
        StressComponent::Zx => strain[5],
        StressComponent::VonMises => (2.0 / 3.0) * von_mises(strain),
    }
}

impl SolidModel {
    pub(crate) fn require_places(&self) -> Result<(), CaseError> {
        for output in self.case.outputs() {
            if let Some(place) = output.quantity.place() {
                self.weights(place)?;
            }
            match &output.quantity {
                Quantity::JointUtilization { face, .. } => {
                    self.mesh.surface(face)?;
                }
                Quantity::ModeI {
                    upper_face,
                    lower_face,
                    tip_m,
                    ..
                } => {
                    self.mesh.surface(upper_face)?;
                    self.mesh.surface(lower_face)?;
                    self.node_at(*tip_m)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn node_at(&self, point: Vector) -> Result<usize, CaseError> {
        let distance = |node: &Vector| norm(subtract(*node, point));
        let (node, nearest) = self
            .mesh
            .points
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
            .expect("a solid mesh has points");
        if distance(nearest) <= POINT_TOLERANCE * self.extent_m() {
            Ok(node)
        } else {
            Err(CaseError::NoMeshPoint {
                point_m: point,
                nearest_m: *nearest,
            })
        }
    }

    pub(crate) fn weights(&self, place: &Place) -> Result<BTreeMap<usize, f64>, CaseError> {
        match place {
            Place::Point { point_m } => Ok([(self.node_at(*point_m)?, 1.)].into()),
            Place::Region { region, .. } => {
                if let Ok(surface) = self.mesh.surface(region) {
                    return Ok(surface.measure.node_share.clone());
                }
                let (_, elements) = self
                    .mesh
                    .volumes
                    .iter()
                    .find(|(name, _)| name == region)
                    .ok_or_else(|| CaseError::UnknownRegion {
                        region: region.to_string(),
                    })?;
                if matches!(
                    place,
                    Place::Region {
                        statistic: Statistic::Mean,
                        ..
                    }
                ) {
                    return Err(CaseError::UnsupportedAnalysis(format!(
                        "the mean over the volume region {region}. Use a boundary region, a minimum or a maximum. The mean over a volume"
                    )));
                }
                let cells: Vec<_> = self.mesh.elements.iter().collect();
                Ok(elements
                    .iter()
                    .flat_map(|&element| cells[element].iter().map(|&node| (node, 1.)))
                    .collect())
            }
        }
    }

    pub(crate) fn at(&self, place: &Place, value: impl Fn(usize) -> f64) -> Result<f64, CaseError> {
        let weights = self.weights(place)?;
        let values = weights.keys().map(|&node| value(node));
        Ok(match place {
            Place::Region {
                statistic: Statistic::Minimum,
                ..
            } => values.fold(f64::INFINITY, f64::min),
            Place::Region {
                statistic: Statistic::Maximum,
                ..
            } => values.fold(f64::NEG_INFINITY, f64::max),
            _ => weights
                .iter()
                .map(|(&node, weight)| weight * value(node))
                .sum(),
        })
    }

    pub(crate) fn outputs(
        &self,
        mut evaluate: impl FnMut(&Output) -> Result<f64, CaseError>,
    ) -> Result<BTreeMap<String, OutputValue>, CaseError> {
        self.case
            .outputs()
            .iter()
            .map(|output| {
                Ok((
                    output.name.to_string(),
                    OutputValue {
                        unit: output.quantity.unit().into(),
                        value: evaluate(output)?,
                        relative_accuracy: output.relative_accuracy,
                    },
                ))
            })
            .collect()
    }
}

impl crate::GeneralCase {
    pub(crate) fn expected_values(
        &self,
        found: &BTreeMap<String, OutputValue>,
    ) -> Vec<ExpectedValue> {
        self.outputs()
            .iter()
            .map(|output| {
                let expected = output.expected.as_ref();
                ExpectedValue {
                    name: output.name.to_string(),
                    unit: output.quantity.unit().into(),
                    measured: found
                        .get(output.name.as_str())
                        .map_or(f64::NAN, |value| value.value),
                    expected: expected.map(|expected| expected.value),
                    relative_tolerance: expected.map_or(output.relative_accuracy, |expected| {
                        expected.relative_tolerance
                    }),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn von_mises_strain_scales_by_two_thirds() {
        let uniaxial = [0.01, -0.005, -0.005, 0.0, 0.0, 0.0];
        assert!((strain_component(StressComponent::VonMises, uniaxial) - 0.01).abs() < 1e-15);
        let shear = [0.0, 0.0, 0.0, 0.01, 0.0, 0.0];
        let expected_shear = (2.0 / 3.0_f64.sqrt()) * 0.01;
        assert!(
            (strain_component(StressComponent::VonMises, shear) - expected_shear).abs() < 1e-15
        );
    }
}
