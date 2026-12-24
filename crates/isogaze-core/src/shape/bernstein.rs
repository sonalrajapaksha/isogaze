use std::sync::OnceLock;

pub(super) const MOST_NODES: usize = 6;
const DEEPEST: u32 = 6;
const MOST_BOXES: usize = 20_000;

type Matrix = [[f64; MOST_NODES]; MOST_NODES];

pub(super) fn sample_places(nodes: usize) -> impl Iterator<Item = f64> {
    (0..nodes).map(move |index| {
        let turn = (2 * index + 1) as f64 * std::f64::consts::PI / (2 * nodes) as f64;
        0.5 * (1.0 - turn.cos())
    })
}

fn basis(nodes: usize, at: f64) -> [f64; MOST_NODES] {
    let mut row = [0.0; MOST_NODES];
    row[0] = 1.0;
    for degree in 1..nodes {
        for index in (0..=degree).rev() {
            let below = if index > 0 { row[index - 1] } else { 0.0 };
            row[index] = (1.0 - at) * row[index] + at * below;
        }
    }
    row
}

fn from_samples(nodes: usize) -> &'static Matrix {
    static FOUND: [OnceLock<Matrix>; MOST_NODES + 1] = [const { OnceLock::new() }; MOST_NODES + 1];
    FOUND[nodes].get_or_init(|| {
        let mut left: Matrix = [[0.0; MOST_NODES]; MOST_NODES];
        for (row, at) in left.iter_mut().zip(sample_places(nodes)) {
            *row = basis(nodes, at);
        }
        let mut right: Matrix = std::array::from_fn(|row| {
            std::array::from_fn(|column| f64::from(u8::from(row == column)))
        });
        for column in 0..nodes {
            let best = (column..nodes)
                .max_by(|&a, &b| left[a][column].abs().total_cmp(&left[b][column].abs()))
                .unwrap_or(column);
            left.swap(column, best);
            right.swap(column, best);
            let pivot = left[column][column];
            for part in 0..nodes {
                left[column][part] /= pivot;
                right[column][part] /= pivot;
            }
            let (used, other) = (left[column], right[column]);
            for row in (0..nodes).filter(|&row| row != column) {
                let share = left[row][column];
                for part in 0..nodes {
                    left[row][part] -= share * used[part];
                    right[row][part] -= share * other[part];
                }
            }
        }
        right
    })
}

#[derive(Clone)]
pub(super) struct Bounded {
    nodes: [usize; 3],
    controls: Vec<f64>,
}

impl Bounded {
    pub(super) fn through(nodes: [usize; 3], samples: Vec<f64>) -> Self {
        let mut bounded = Self {
            nodes,
            controls: samples,
        };
        for (axis, &count) in nodes.iter().enumerate() {
            let matrix = from_samples(count);
            bounded.along(axis, |line| {
                let samples = *line;
                for (control, row) in line.iter_mut().zip(matrix) {
                    *control = row.iter().zip(samples).map(|(a, b)| a * b).sum();
                }
            });
        }
        bounded
    }

    fn along(&mut self, axis: usize, change: impl Fn(&mut [f64; MOST_NODES])) {
        let count = self.nodes[axis];
        let step: usize = self.nodes[axis + 1..].iter().product();
        for start in (0..self.controls.len()).filter(|start| (start / step).is_multiple_of(count)) {
            let mut line = [0.0; MOST_NODES];
            for (index, value) in line[..count].iter_mut().enumerate() {
                *value = self.controls[start + index * step];
            }
            change(&mut line);
            for (index, value) in line[..count].iter().enumerate() {
                self.controls[start + index * step] = *value;
            }
        }
    }

    fn halves(&self, axis: usize) -> [Self; 2] {
        let count = self.nodes[axis];
        let [mut first, mut second] = [self.clone(), self.clone()];
        first.along(axis, |line| {
            for round in 1..count {
                for index in (round..count).rev() {
                    line[index] = 0.5 * (line[index - 1] + line[index]);
                }
            }
        });
        second.along(axis, |line| {
            for round in 1..count {
                for index in 0..count - round {
                    line[index] = 0.5 * (line[index] + line[index + 1]);
                }
            }
        });
        [first, second]
    }

    fn lowest_corner(&self) -> f64 {
        let [a, b, c] = self.nodes;
        (0..8)
            .map(|corner: usize| {
                let end = |axis: usize, count: usize| (corner >> axis & 1) * (count - 1);
                self.controls[(end(0, a) * b + end(1, b)) * c + end(2, c)]
            })
            .fold(f64::INFINITY, f64::min)
    }

    pub(super) fn goes_below(self, surely_below: f64, allowed: f64) -> bool {
        let mut left = vec![(self, 0)];
        let mut seen = 0;
        while let Some((part, depth)) = left.pop() {
            seen += 1;
            if part.lowest_corner() < surely_below {
                return true;
            }
            if part.controls.iter().all(|&control| control >= allowed) {
                continue;
            }
            if depth == DEEPEST || seen == MOST_BOXES {
                return true;
            }
            let nodes = part.nodes;
            let mut parts = vec![part];
            for axis in (0..3).filter(|&axis| nodes[axis] > 1) {
                parts = parts.iter().flat_map(|part| part.halves(axis)).collect();
            }
            left.extend(parts.into_iter().map(|part| (part, depth + 1)));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_reproduce_the_samples_and_bound_every_value() {
        let of = |[x, y, z]: [f64; 3]| (x - 0.3).powi(3) * (1.0 + y * y) - 0.2 * z * x + 0.1;
        let nodes = [4, 3, 2];
        let mut samples = Vec::new();
        for x in sample_places(nodes[0]) {
            for y in sample_places(nodes[1]) {
                samples.extend(sample_places(nodes[2]).map(|z| of([x, y, z])));
            }
        }
        let bounded = Bounded::through(nodes, samples);
        let least = bounded
            .controls
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        for x in 0..=10 {
            for y in 0..=10 {
                for z in 0..=10 {
                    let at = [x, y, z].map(|part| f64::from(part) / 10.0);
                    let rows: [_; 3] = std::array::from_fn(|axis| basis(nodes[axis], at[axis]));
                    let mut value = 0.0;
                    for (index, control) in bounded.controls.iter().enumerate() {
                        value += control
                            * rows[0][index / 6]
                            * rows[1][index / 2 % 3]
                            * rows[2][index % 2];
                    }
                    assert!((value - of(at)).abs() < 1e-13);
                    assert!(value >= least - 1e-13);
                }
            }
        }
    }

    #[test]
    fn a_narrow_dip_between_the_samples_is_found() {
        let nodes = [3, 1, 1];
        let dip = |depth: f64| {
            let samples = sample_places(3)
                .map(|x| (x - 0.4567).powi(2) - depth)
                .collect();
            Bounded::through(nodes, samples)
        };
        assert!(dip(2e-3).goes_below(-1e-9, -1e-3));
        assert!(!dip(0.0).goes_below(-1e-9, -1e-3));
        assert!(!dip(-0.1).goes_below(-1e-9, -1e-3));
    }
}
