use super::{Element, Family, MAX_NODES};

impl Element {
    pub fn bends(&self, values: &[f64]) -> [f64; MAX_NODES] {
        let mut bends = [0.0; MAX_NODES];
        for edge in self.edges {
            if let Some(middle) = edge.middle {
                let [a, b] = edge.ends.map(|end| values[end]);
                bends[middle] = values[middle] - (a + 0.5 * (b - a));
            }
        }
        let mean = |nodes: &[usize]| {
            let first = values[nodes[0]];
            let sum: f64 = nodes.iter().map(|&node| values[node] - first).sum();
            first + sum / nodes.len() as f64
        };
        let mut set_face = |face: &[usize]| {
            let edges: f64 = face[4..8].iter().map(|&node| bends[node]).sum();
            bends[face[8]] = values[face[8]] - mean(&face[..4]) - 0.5 * edges;
        };
        match self.nodes {
            9 => set_face(&[0, 1, 2, 3, 4, 5, 6, 7, 8]),
            27 => {
                for face in self.faces {
                    set_face(face);
                }
                let edges: f64 = bends[8..20].iter().sum();
                let faces: f64 = bends[20..26].iter().sum();
                bends[26] =
                    values[26] - mean(&[0, 1, 2, 3, 4, 5, 6, 7]) - 0.25 * edges - 0.5 * faces;
            }
            _ => {}
        }
        bends
    }

    pub fn range(&self, values: &[f64]) -> [f64; 2] {
        let mut range = [f64::INFINITY, f64::NEG_INFINITY];
        for &value in &values[..self.corners] {
            range = [range[0].min(value), range[1].max(value)];
        }
        if !self.is_quadratic() {
            return range;
        }
        let bends = self.bends(values);
        let edge_nodes = self.corners..self.corners + self.edges.len();
        let (edge_sum, face_sum) = match self.family {
            Family::Line => (1.0, 0.0),
            Family::Triangle => (4.0 / 3.0, 0.0),
            Family::Tetrahedron => (1.5, 0.0),
            Family::Quad => (2.0, 1.0),
            Family::Wedge => (7.0 / 3.0, 0.0),
            Family::Pyramid | Family::Hexahedron => (3.0, 3.0),
        };
        let mut widen = |nodes: std::ops::Range<usize>, most: f64| {
            let (low, high) = bends[nodes]
                .iter()
                .fold((0.0_f64, 0.0_f64), |(low, high), &bend| {
                    (low.min(bend), high.max(bend))
                });
            range = [range[0] + most * low, range[1] + most * high];
        };
        widen(edge_nodes.clone(), edge_sum);
        match self.nodes {
            9 => widen(8..9, face_sum),
            27 => {
                widen(20..26, face_sum);
                widen(26..27, 1.0);
            }
            _ => {}
        }
        range
    }

    pub fn straight_error(&self, values: &[f64], level: u32) -> f64 {
        if !self.is_quadratic() {
            return 0.0;
        }
        let signed = self.bends(values);
        let diagonal = signed[6] + signed[8] - signed[4] - signed[5] - signed[7] - signed[9];
        let bends = signed.map(f64::abs);
        let parts = f64::from(1_u32 << level);
        let edge_nodes = self.corners..self.corners + self.edges.len();
        let largest = |nodes: &[usize]| nodes.iter().fold(0.0_f64, |sum, &n| sum.max(bends[n]));
        let edges = match self.family {
            Family::Quad => largest(&[4, 6]) + largest(&[5, 7]),
            Family::Hexahedron => {
                largest(&[8, 10, 12, 14]) + largest(&[9, 11, 13, 15]) + largest(&[16, 17, 18, 19])
            }
            Family::Pyramid => return bends[edge_nodes].iter().sum::<f64>() / parts,
            Family::Line => bends[2],
            Family::Triangle => 4.0 / 3.0 * largest(&[3, 4, 5]),
            Family::Tetrahedron => 1.5 * largest(&[4, 5, 6, 7, 8, 9]).max(diagonal.abs()),
            Family::Wedge => 4.0 / 3.0 * largest(&[6, 7, 8, 9, 10, 11]) + largest(&[12, 13, 14]),
        };
        let inner = match self.nodes {
            9 => 2.0 * bends[8],
            27 => {
                let pairs = largest(&[20, 21]) + largest(&[22, 23]) + largest(&[24, 25]);
                2.0 * pairs + 3.0 * bends[26]
            }
            _ => 0.0,
        };
        (edges + inner) / (parts * parts)
    }

    pub fn flat_error(&self, values: &[f64], level: u32) -> f64 {
        let parts = f64::from(1_u32 << level);
        let bends = self.bends(values);
        let twist = match self.family {
            Family::Line | Family::Triangle | Family::Tetrahedron => 0.0,
            Family::Quad => self.lattice_twist(values, &bends, [0, 1, 2]) / parts,
            Family::Hexahedron => {
                let pairs = [[0, 1, 2], [1, 2, 0], [2, 0, 1]];
                pairs
                    .map(|axes| self.lattice_twist(values, &bends, axes))
                    .iter()
                    .sum::<f64>()
                    / parts
            }
            Family::Wedge => {
                let rise = |corner: usize| values[corner + 3] - values[corner];
                let upright = |corner: usize| bends[12 + corner];
                let sides: f64 = (6..9)
                    .map(|node| (bends[node + 3] - bends[node]).abs())
                    .sum();
                let slope = |corner: usize| {
                    (rise(corner) - rise(0)).abs()
                        + 4.0 * (upright(corner) - upright(0)).abs()
                        + 4.0 * sides
                };
                (slope(1) + slope(2)) / parts
            }
            Family::Pyramid => (values[0] - values[1] + values[2] - values[3]).abs(),
        };
        self.straight_error(values, level) + 0.25 * twist / parts
    }

    fn lattice_twist(&self, values: &[f64], bends: &[f64; MAX_NODES], axes: [usize; 3]) -> f64 {
        let mut parts = [[[0.0; 3]; 3]; 3];
        for node in 0..self.nodes {
            let place = self.node_place(node).map(|part| (2.0 * part) as usize);
            let [i, j, k] = axes.map(|axis| place[axis]);
            parts[k][i][j] = if node < self.corners {
                values[node]
            } else {
                bends[node]
            };
        }
        let [low, middle, high] = parts.map(|part| {
            (part[0][0] - part[0][2] - part[2][0] + part[2][2]).abs()
                + 4.0 * (part[1][0] - part[1][2]).abs()
                + 4.0 * (part[0][1] - part[2][1]).abs()
                + 16.0 * part[1][1].abs()
        });
        low.max(high) + middle
    }
}
