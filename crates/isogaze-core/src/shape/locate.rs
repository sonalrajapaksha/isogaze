use super::{Element, Family};

const INSIDE: f64 = 1e-9;
const MISS: f64 = 1e-10;
const STEPS: usize = 60;
const HALVINGS: usize = 8;

impl Element {
    pub fn contains(&self, at: [f64; 3]) -> bool {
        let [r, s, t] = at;
        let inside = |parts: &[f64]| parts.iter().all(|&part| part >= -INSIDE);
        match self.family {
            Family::Line => inside(&[r, 1.0 - r]),
            Family::Triangle => inside(&[r, s, 1.0 - r - s]),
            Family::Quad => inside(&[r, s, 1.0 - r, 1.0 - s]),
            Family::Tetrahedron => inside(&[r, s, t, 1.0 - r - s - t]),
            Family::Wedge => inside(&[r, s, 1.0 - r - s, t, 1.0 - t]),
            Family::Pyramid | Family::Hexahedron => inside(&[r, s, t, 1.0 - r, 1.0 - s, 1.0 - t]),
        }
    }

    pub fn locate(&'static self, nodes: &[[f64; 3]], target: [f64; 3]) -> Option<[f64; 3]> {
        if self.dimension != 3 || nodes.len() != self.nodes {
            return None;
        }
        let mut low = [0.0; 3];
        let mut size = 0.0_f64;
        let mut outside = false;
        for axis in 0..3 {
            let mut parts = [0.0; super::MAX_NODES];
            for (part, node) in parts.iter_mut().zip(nodes) {
                *part = node[axis];
            }
            let [start, end] = self.range(&parts[..self.nodes]);
            let margin = INSIDE * (end - start) + 4.0 * f64::EPSILON * start.abs().max(end.abs());
            outside |= target[axis] < start - margin || target[axis] > end + margin;
            low[axis] = start;
            size = size.max(end - start);
        }
        if outside || size <= 0.0 {
            return None;
        }
        let near = |point: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|axis| (point[axis] - low[axis]) / size)
        };
        let mut shape = [[0.0; 3]; super::MAX_NODES];
        for (scaled, &node) in shape.iter_mut().zip(nodes) {
            *scaled = near(node);
        }
        let shape = &shape[..self.nodes];
        let target = near(target);
        let middle = match self.family {
            Family::Tetrahedron => [0.25; 3],
            Family::Wedge => [1.0 / 3.0, 1.0 / 3.0, 0.5],
            Family::Pyramid => [0.5, 0.5, 0.2],
            _ => [0.5; 3],
        };
        if let Some(at) = self.search(shape, target, middle) {
            return Some(at);
        }
        let mut starts: Vec<(f64, [f64; 3])> = self
            .split(2)
            .places
            .iter()
            .map(|place| (distance(self.position(shape, place.at), target), place.at))
            .collect();
        starts.sort_by(|a, b| a.0.total_cmp(&b.0));
        starts
            .into_iter()
            .take(6)
            .find_map(|(_, start)| self.search(shape, target, start))
    }

    fn search(&self, shape: &[[f64; 3]], target: [f64; 3], start: [f64; 3]) -> Option<[f64; 3]> {
        let mut at = start;
        if self.family == Family::Pyramid {
            at[2] = at[2].min(1.0 - 1e-6);
        }
        let mut miss = distance(self.position(shape, at), target);
        for _ in 0..STEPS {
            let position = self.position(shape, at);
            let residual = std::array::from_fn(|axis| target[axis] - position[axis]);
            let Some(step) = solve(self.tangents(shape, at), residual) else {
                break;
            };
            let length = step.iter().fold(0.0_f64, |most, part| most.max(part.abs()));
            let mut factor = if length > 0.5 { 0.5 / length } else { 1.0 };
            let mut best = None;
            for _ in 0..HALVINGS {
                let next = std::array::from_fn(|axis| at[axis] + factor * step[axis]);
                let found = distance(self.position(shape, next), target);
                if found < miss {
                    best = Some((next, found));
                    break;
                }
                factor *= 0.5;
            }
            let Some((next, found)) = best else { break };
            (at, miss) = (next, found);
            if length < 1e-15 {
                break;
            }
        }
        if self.family == Family::Pyramid && miss > MISS {
            let apex = [0.5, 0.5, 1.0];
            if distance(self.position(shape, apex), target) <= MISS {
                return Some(apex);
            }
        }
        (miss <= MISS && self.contains(at)).then_some(at)
    }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3)
        .map(|axis| (a[axis] - b[axis]).powi(2))
        .sum::<f64>()
        .sqrt()
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn solve([a, b, c]: [[f64; 3]; 3], target: [f64; 3]) -> Option<[f64; 3]> {
    let volume = dot(a, cross(b, c));
    if volume.abs() <= 1e-30 {
        return None;
    }
    Some([
        dot(target, cross(b, c)) / volume,
        dot(a, cross(target, c)) / volume,
        dot(a, cross(b, target)) / volume,
    ])
}
