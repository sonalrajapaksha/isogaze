use crate::{
    SolveError,
    geometry::{Vector, norm, subtract},
    local_refinement::MINIMUM_REFINEMENT,
};
use isogaze_core::Dataset;
use serde::{Deserialize, Serialize};

pub const MOST_PLACES: usize = 2500;
const PLACES_PER_STEP: usize = 800;
const GROWTH: f64 = 0.3;
const REACH: f64 = 0.35;
const USUAL_SLOPE: f64 = -4.;
const ENERGY_RATIO: f64 = 1.6;
const ADAPTED_SHARE: f64 = 0.41;
const ADAPTED_PEAK: Peak = Peak {
    ratio: 2.5,
    share: 0.8,
};
const CHECKED_PEAK: Peak = Peak {
    ratio: 2.5,
    share: 0.4,
};
const WORTH_ADAPTING: f64 = 1.08;
const REFINED: f64 = 1.7;
const NEAR_PEAK: [f64; 4] = [0.85, 0.92, 0.97, 1.];
const SAME_SIZE: f64 = 1.15;
const REGULAR_EDGE: f64 = 1.05;
const FLAT_EDGE: f64 = 0.2;
const MEMORY_SHARE: f64 = 0.9;
const MEMORY_GROWTH: f64 = 1.25;
const USUAL_BYTES_PER_CELL: f64 = 25_000.;
const ITERATIVE_BYTES_PER_CELL: f64 = 12_000.;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefinedPlace {
    pub at_m: Vector,
    pub reach_m: f64,
    pub size_m: f64,
}

impl RefinedPlace {
    fn size_at(&self, point: Vector) -> f64 {
        let beyond = norm(subtract(self.at_m, point)) - self.reach_m;
        self.size_m + GROWTH * beyond.max(0.)
    }

    pub(crate) fn is_valid(&self, largest_m: f64) -> bool {
        self.at_m.iter().all(|value| value.is_finite())
            && self.reach_m.is_finite()
            && self.reach_m >= 0.
            && self.size_m > 0.
            && self.size_m <= largest_m
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cell {
    pub centre_m: Vector,
    pub size_m: f64,
    pub edge_m: f64,
    pub energy: f64,
    pub nearness: f64,
}

struct Peak {
    ratio: f64,
    share: f64,
}

impl Cell {
    fn target(&self, ratio: f64) -> f64 {
        let flatness = ((self.edge_m / self.size_m - REGULAR_EDGE) / FLAT_EDGE).clamp(0., 1.);
        self.edge_m / ratio.powf(1. + flatness / 2.)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Plan {
    pub places: Vec<RefinedPlace>,
    pub ratio: f64,
    pub cells: f64,
}

pub(crate) fn affordable_cells(cells: usize, peak_bytes: Option<u64>, allowed_bytes: u64) -> f64 {
    let allowed = allowed_bytes as f64 * MEMORY_SHARE;
    match peak_bytes.filter(|&bytes| bytes > 0) {
        Some(peak) => cells as f64 * (allowed / peak as f64).powf(1. / MEMORY_GROWTH),
        None => allowed / USUAL_BYTES_PER_CELL,
    }
}

pub(crate) fn iterative_cells(allowed_bytes: u64) -> f64 {
    allowed_bytes as f64 * MEMORY_SHARE / ITERATIVE_BYTES_PER_CELL
}

pub(crate) fn first_cells(allowed_bytes: u64) -> f64 {
    affordable_cells(0, None, allowed_bytes) / ENERGY_RATIO.powi(3)
}

pub(crate) fn measured(
    dataset: &Dataset,
    energies: &[f64],
    nearness: &[f64],
) -> Result<Vec<Cell>, SolveError> {
    crate::local_refinement::solid_cells(dataset)?
        .into_iter()
        .zip(energies)
        .map(|(nodes, &energy)| {
            let corners: Vec<Vector> = nodes
                .iter()
                .take(if nodes.len() == 10 { 4 } else { nodes.len() })
                .map(|&node| dataset.points[node as usize])
                .collect();
            let lengths: Vec<f64> = (0..corners.len())
                .flat_map(|a| (0..a).map(move |b| (a, b)))
                .map(|(a, b)| norm(subtract(corners[a], corners[b])))
                .collect();
            Ok(Cell {
                centre_m: std::array::from_fn(|axis| {
                    corners.iter().map(|point| point[axis]).sum::<f64>() / corners.len() as f64
                }),
                size_m: crate::local_refinement::cell_size(&dataset.points, nodes)?,
                edge_m: lengths.iter().sum::<f64>() / lengths.len() as f64,
                energy,
                nearness: nodes
                    .iter()
                    .map(|&node| nearness[node as usize])
                    .fold(0., f64::max),
            })
        })
        .collect()
}

pub(crate) fn adapted(cells: &[Cell], affordable: f64) -> Option<Plan> {
    let budget = affordable * ADAPTED_SHARE;
    (budget >= cells.len() as f64 * WORTH_ADAPTING)
        .then(|| plan_until(cells, budget, f64::INFINITY, ADAPTED_PEAK))
}

pub(crate) fn plan(cells: &[Cell], affordable: f64) -> Plan {
    plan_until(cells, affordable, ENERGY_RATIO, CHECKED_PEAK)
}

fn plan_until(cells: &[Cell], affordable: f64, energy_ratio: f64, peak: Peak) -> Plan {
    let added = |ratio: f64| ratio.powi(3) - 1.;
    let mut total = cells.len() as f64;
    let room = (affordable - total).max(0.) * peak.share;
    let near = NEAR_PEAK
        .into_iter()
        .find(|&level| {
            let count = cells.iter().filter(|cell| cell.nearness >= level).count();
            count as f64 * added(peak.ratio) <= room
        })
        .unwrap_or(1.);
    let mut ratios: Vec<f64> = cells
        .iter()
        .map(|cell| {
            if cell.nearness >= near {
                peak.ratio
            } else {
                1.
            }
        })
        .collect();
    total += ratios.iter().map(|&ratio| added(ratio)).sum::<f64>();
    let whole: f64 = cells.iter().map(|cell| cell.energy * cell.size_m).sum();
    let mut left: f64 = cells
        .iter()
        .zip(&ratios)
        .map(|(cell, ratio)| cell.energy * cell.size_m / ratio)
        .sum();
    let mut order: Vec<usize> = (0..cells.len()).filter(|&at| ratios[at] == 1.).collect();
    let weight = |at: usize| cells[at].energy * cells[at].size_m;
    order.sort_by(|&a, &b| weight(b).total_cmp(&weight(a)));
    for at in order {
        if whole >= left * energy_ratio || total + added(REFINED) > affordable {
            break;
        }
        ratios[at] = REFINED;
        left -= weight(at) * (1. - 1. / REFINED);
        total += added(REFINED);
    }
    Plan {
        places: cover(cells, &ratios),
        ratio: if left > 0. { whole / left } else { 1. },
        cells: total,
    }
}

fn cover(cells: &[Cell], ratios: &[f64]) -> Vec<RefinedPlace> {
    let mut wanted: Vec<(&Cell, f64)> = cells
        .iter()
        .zip(ratios)
        .filter(|(_, ratio)| **ratio > 1.)
        .map(|(cell, &ratio)| (cell, cell.target(ratio)))
        .collect();
    wanted.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut spread = REACH;
    loop {
        let mut places: Vec<RefinedPlace> = Vec::new();
        for (cell, size_m) in &wanted {
            let covered = places
                .iter()
                .any(|place| place.size_at(cell.centre_m) <= size_m * SAME_SIZE);
            if !covered {
                places.push(RefinedPlace {
                    at_m: cell.centre_m,
                    reach_m: spread * cell.edge_m,
                    size_m: *size_m,
                });
            }
        }
        if places.len() <= PLACES_PER_STEP {
            return places;
        }
        spread *= 1.25;
    }
}

impl Plan {
    pub(crate) fn is_enough(&self) -> bool {
        self.ratio >= MINIMUM_REFINEMENT
    }
}

pub(crate) fn next_factor(tried: &[(f64, usize)], coarse_cells: usize, aimed: f64) -> f64 {
    let added = |cells: f64| (cells - coarse_cells as f64).max(1.);
    let wanted = added(aimed);
    let Some(&(factor, cells)) = tried.last() else {
        return 1.;
    };
    let growth = added(cells as f64);
    let slope = tried
        .iter()
        .rev()
        .skip(1)
        .find(|(other, _)| (other / factor).ln().abs() > 1e-3)
        .map(|&(other, cells)| (added(cells as f64) / growth).ln() / (other / factor).ln())
        .filter(|slope| *slope < -1.)
        .unwrap_or(USUAL_SLOPE);
    (factor * (wanted / growth).powf(1. / slope)).clamp(factor * 0.7, factor * 1.4)
}

pub(crate) fn coarser(places: &[RefinedPlace], factor: f64, largest_m: f64) -> Vec<RefinedPlace> {
    places
        .iter()
        .map(|place| RefinedPlace {
            size_m: (place.size_m * factor).min(largest_m),
            ..*place
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(count: usize, energy: impl Fn(usize) -> f64) -> Vec<Cell> {
        (0..count)
            .map(|at| Cell {
                centre_m: [at as f64, 0., 0.],
                size_m: 1.,
                edge_m: 1.,
                energy: energy(at),
                nearness: if at == 0 { 1. } else { 0. },
            })
            .collect()
    }

    #[test]
    fn cells_without_energy_stay_as_they_are() {
        let cells = row(1000, |at| if at < 100 { 1. } else { 0. });
        let plan = plan(&cells, 2000.);
        assert!(plan.is_enough());
        assert!(plan.cells < 1400.);
        assert!(plan.places.iter().all(|place| place.at_m[0] < 100.));
        assert!(plan.places.iter().any(|place| place.at_m[0] == 0.));
        assert!(plan.places.iter().all(|place| place.size_m < 0.7));
    }

    #[test]
    fn a_small_first_mesh_is_adapted_and_leaves_room_for_the_check() {
        let cells = row(1000, |at| if at < 300 { 1. } else { 0.01 });
        let adapted = adapted(&cells, 4000.).unwrap();
        assert!(adapted.cells > 1500. && adapted.cells <= 4000. * ADAPTED_SHARE);
        assert!(super::adapted(&cells, 1800.).is_none());
    }

    #[test]
    fn a_mesh_that_already_fills_the_memory_gets_no_plan() {
        let cells = row(1000, |_| 1.);
        assert!(!plan(&cells, 1100.).is_enough());
        assert!(plan(&cells, 4000.).is_enough());
    }

    #[test]
    fn the_first_solve_sets_what_the_memory_allows() {
        let known = affordable_cells(10_000, Some(200_000_000), 500_000_000);
        assert!(known > 18_000. && known < 20_000.);
        assert_eq!(affordable_cells(10_000, None, 500_000_000), 18_000.);
        assert!(first_cells(500_000_000) * ENERGY_RATIO.powi(3) <= 18_000.1);
    }

    #[test]
    fn the_next_mesh_learns_from_the_meshes_before_it() {
        let cells = |factor: f64| 10_000 + (15_000. * factor.powi(-6)) as usize;
        let mut tried = Vec::new();
        for _ in 0..3 {
            let factor = next_factor(&tried, 10_000, 20_000.);
            tried.push((factor, cells(factor)));
        }
        assert!(tried[0].1.abs_diff(20_000) > 4_000);
        assert!(tried[2].1.abs_diff(20_000) < 200, "{tried:?}");
    }

    #[test]
    fn many_places_are_merged_until_they_fit_the_limit() {
        let cells = row(5000, |_| 1.);
        assert!(cover(&cells, &vec![1.6; 5000]).len() <= PLACES_PER_STEP);
    }
}
