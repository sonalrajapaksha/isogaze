use crate::{
    SolveError, calculix,
    geometry::{Vector, cross, dot, subtract},
};
use isogaze_core::Dataset;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MINIMUM_REFINEMENT: f64 = 1.3;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, schemars::JsonSchema)]
pub struct Probe {
    pub at_mm: Vector,
    pub size_mm: f64,
    pub incident_cells: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default, schemars::JsonSchema)]
pub struct Sampling {
    pub sites: BTreeMap<String, Probe>,
    pub values: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct Comparison {
    pub ratios: BTreeMap<String, f64>,
    pub change: BTreeMap<String, f64>,
    pub remaining_error: BTreeMap<String, f64>,
    pub order: u8,
}

pub(crate) fn relative_change(value: f64, other: f64) -> f64 {
    if value == other {
        0.
    } else if value == 0. {
        f64::MAX
    } else {
        ((value - other) / value).abs().min(f64::MAX)
    }
}

fn refused(reason: &str) -> SolveError {
    SolveError::InvalidMesh(reason.into())
}

fn peak_node(dataset: &Dataset, name: &str, components: usize) -> Result<usize, SolveError> {
    let field = calculix::point_field(dataset, name, components)?;
    let squared = |node: usize| {
        (0..components)
            .map(|i| {
                field
                    .values
                    .value_f64(node * components + i)
                    .unwrap_or(f64::NAN)
                    .powi(2)
            })
            .sum::<f64>()
    };
    (0..dataset.points.len())
        .max_by(|&a, &b| squared(a).total_cmp(&squared(b)))
        .filter(|&at| squared(at).is_finite())
        .ok_or_else(|| refused("Missing finite values at the displacement peak."))
}

fn cell_volume(points: &[Vector], nodes: &[u64]) -> Result<f64, SolveError> {
    if nodes.iter().any(|&n| n as usize >= points.len()) {
        return Err(refused("Missing cell vertex."));
    }
    let p = |at: usize| points[nodes[at] as usize];
    let tet = |[a, b, c, d]: [usize; 4]| {
        dot(
            cross(subtract(p(b), p(a)), subtract(p(c), p(a))),
            subtract(p(d), p(a)),
        )
        .abs()
            / 6.
    };
    match nodes.len() {
        4 | 10 => Ok(tet([0, 1, 2, 3])),
        8 | 20 => Ok([
            [0, 1, 2, 6],
            [0, 2, 3, 6],
            [0, 3, 7, 6],
            [0, 7, 4, 6],
            [0, 4, 5, 6],
            [0, 5, 1, 6],
        ]
        .into_iter()
        .map(tet)
        .sum()),
        _ => Err(refused(
            "Cannot measure a local solid element size for this cell.",
        )),
    }
}

fn probe(dataset: &Dataset, nodes: &BTreeSet<usize>) -> Result<Probe, SolveError> {
    let mut total = 0.;
    let mut cells = 0;
    let mut start = 0;
    for &end in dataset.cells.offsets.iter() {
        let ids = dataset
            .cells
            .connectivity
            .get(start..end as usize)
            .ok_or_else(|| refused("Invalid cell offsets."))?;
        start = end as usize;
        if !ids.iter().any(|n| nodes.contains(&(*n as usize))) {
            continue;
        }
        let regular = if matches!(ids.len(), 4 | 10) {
            6. * std::f64::consts::SQRT_2
        } else {
            1.
        };
        total += regular * cell_volume(&dataset.points, ids)?;
        cells += 1;
    }
    if cells == 0 || !total.is_finite() || total <= 0. {
        return Err(refused("No positive solid cells touch the measured site."));
    }
    let mut at_mm = [0.; 3];
    for &id in nodes {
        if id >= dataset.points.len() {
            return Err(refused("Missing peak vertex."));
        }
        for (sum, v) in at_mm.iter_mut().zip(dataset.points[id]) {
            *sum += v * 1000. / nodes.len() as f64;
        }
    }
    Ok(Probe {
        at_mm,
        size_mm: 1000. * (total / cells as f64).cbrt(),
        incident_cells: cells,
    })
}

impl Sampling {
    pub(crate) fn displacement(dataset: &Dataset, value: f64) -> Result<Self, SolveError> {
        let mut result = Self::default();
        let node = peak_node(dataset, "displacement_m", 3)?;
        result.add("displacement", dataset, &[node].into(), value)?;
        Ok(result)
    }

    pub(crate) fn add(
        &mut self,
        name: &str,
        data: &Dataset,
        nodes: &BTreeSet<usize>,
        value: f64,
    ) -> Result<(), SolveError> {
        self.sites.insert(name.into(), probe(data, nodes)?);
        self.values.insert(name.into(), value);
        Ok(())
    }

    pub(crate) fn compare(&self, coarse: &Self) -> Result<Comparison, String> {
        if !self.values.contains_key("displacement")
            || !self.sites.contains_key("displacement")
            || self.sites.keys().ne(coarse.sites.keys())
            || self.values.keys().ne(coarse.values.keys())
        {
            return Err(
                "The two meshes need the same measured peak locations and displacement region."
                    .into(),
            );
        }
        let mut ratios = BTreeMap::new();
        for (name, site) in &self.sites {
            let old = &coarse.sites[name];
            if ![site, old].into_iter().all(|entry| {
                entry.size_mm.is_finite() && entry.size_mm > 0. && entry.incident_cells > 0
            }) {
                return Err(format!("Missing local element sizes for {name}."));
            }
            ratios.insert(name.clone(), old.size_mm / site.size_mm);
        }
        let mut change = BTreeMap::new();
        let mut remaining_error = BTreeMap::new();
        let smallest = ratios.values().copied().fold(f64::INFINITY, f64::min);
        for (name, value) in &self.values {
            let delta = relative_change(*value, coarse.values[name]);
            let ratio = ratios.get(name).copied().unwrap_or(smallest);
            change.insert(name.clone(), delta);
            if ratio > 1. {
                remaining_error.insert(
                    name.clone(),
                    if delta == 0. {
                        0.
                    } else {
                        (delta / (ratio - 1.)).min(f64::MAX)
                    },
                );
            }
        }
        Ok(Comparison {
            ratios,
            change,
            remaining_error,
            order: 1,
        })
    }
}

impl Comparison {
    pub(crate) fn minimum(&self) -> Option<(&str, f64)> {
        self.ratios
            .iter()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(key, value)| (key.as_str(), *value))
    }
    pub(crate) fn check(&self, target: f64) -> Result<String, String> {
        if self.order != 1
            || !self.change.contains_key("displacement")
            || !self.ratios.contains_key("displacement")
        {
            return Err("Missing measured displacement refinement.".into());
        }
        let (site, ratio) = self
            .minimum()
            .ok_or("Missing measured refinement ratios.")?;
        if !(ratio >= MINIMUM_REFINEMENT && ratio.is_finite()) {
            let details = self
                .ratios
                .iter()
                .map(|(key, r)| {
                    let delta = self.change.get(key).copied().unwrap_or_default();
                    let residual = self.remaining_error.get(key).map_or_else(
                        || "unavailable".to_string(),
                        |e| format!("{:.3}%", 100. * e),
                    );
                    format!(
                        "{key} {r:.4} (change {:.3}%, estimated remaining error {residual})",
                        100. * delta
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "The measured refinement ratio at {site} is {ratio:.4}, below the required {MINIMUM_REFINEMENT}. Measured ratios: {details}."
            ));
        }
        let mut peak = 0_f64;
        let mut remaining = 0_f64;
        for (name, change) in &self.change {
            let error = self
                .remaining_error
                .get(name)
                .ok_or_else(|| format!("Missing error estimate for {name}."))?;
            if !(*change >= 0. && *error >= 0. && *change <= target && *error <= target) {
                return Err(format!(
                    "{name} at a minimum measured ratio of {ratio:.4} changed by {:.3}%, with {:.3}% remaining error estimated against {:.3}% allowed.",
                    change * 100.,
                    error * 100.,
                    target * 100.
                ));
            }
            peak = peak.max(*change);
            remaining = remaining.max(*error);
        }
        Ok(format!(
            "The smallest measured refinement ratio was {ratio:.4} at {site}. The largest change was {:.3}% and the largest estimated remaining error was {:.3}% by first-order Richardson extrapolation, against {:.3}% allowed.",
            peak * 100.,
            remaining * 100.,
            target * 100.
        ))
    }
}

pub(crate) fn output_nodes(
    model: &crate::solid_analysis::SolidModel,
    name: &str,
    data: &Dataset,
    value: f64,
) -> Result<BTreeSet<usize>, SolveError> {
    use crate::{
        general::{Place, Quantity, Statistic},
        solid_analysis::outputs::{stress_component, vector_component},
    };
    let output = model
        .case
        .outputs()
        .iter()
        .find(|q| format!("outputs/{}/value", q.name) == name)
        .ok_or_else(|| refused("Missing output location."))?;
    if let Quantity::ReactionForce { region, .. } = &output.quantity {
        return Ok(model
            .mesh
            .surface(region)?
            .measure
            .nodes
            .iter()
            .copied()
            .collect());
    }
    let place = output
        .quantity
        .place()
        .ok_or_else(|| refused("Missing output region."))?;
    let nodes = model
        .weights(place)
        .map_err(|e| refused(&e.to_string()))?
        .into_keys();
    if !matches!(
        place,
        Place::Region {
            statistic: Statistic::Maximum | Statistic::Minimum,
            ..
        }
    ) {
        return Ok(nodes.collect());
    }
    let (field, width) = match &output.quantity {
        Quantity::Stress { .. } => (calculix::point_field(data, "stress_pa", 6)?, 6),
        Quantity::Displacement { .. } => (calculix::point_field(data, "displacement_m", 3)?, 3),
        _ => return Err(refused("Cannot measure this peak.")),
    };
    let difference = |node: usize| {
        let at = |i: usize| field.values.value_f64(width * node + i).unwrap_or(f64::NAN);
        let measured = match &output.quantity {
            Quantity::Stress { component, .. } => {
                stress_component(*component, std::array::from_fn(at))
            }
            Quantity::Displacement { component, .. } => {
                vector_component(*component, std::array::from_fn(at))
            }
            _ => f64::NAN,
        };
        (value - measured).abs()
    };
    let node = nodes
        .min_by(|&a, &b| difference(a).total_cmp(&difference(b)))
        .filter(|&node| difference(node).is_finite())
        .ok_or_else(|| refused("Missing judged peak."))?;
    Ok([node].into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recorded_peak_sizes_follow_the_incident_corner_volumes() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/products/bracket/local-review/measurements.json");
        let record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixtures).unwrap()).unwrap();
        for attempt in record["attempts"].as_array().unwrap().iter().take(2) {
            let sample: Sampling = serde_json::from_value(attempt["local"].clone()).unwrap();
            for (name, site) in sample.sites {
                let neighbours = &attempt["patches"][&name]["corners_mm"];
                let points: Vec<[Vector; 4]> = serde_json::from_value(neighbours.clone()).unwrap();
                assert_eq!(site.incident_cells, points.len());
                let volume = points
                    .iter()
                    .map(|tet| cell_volume(tet, &[0, 1, 2, 3]).unwrap())
                    .sum::<f64>()
                    / points.len() as f64;
                assert!(
                    ((6. * std::f64::consts::SQRT_2 * volume).cbrt() - site.size_mm).abs() < 1e-9
                );
            }
        }
    }
}
