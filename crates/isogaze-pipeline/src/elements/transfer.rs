use crate::{SolveError, geometry::*};

#[derive(Debug, Clone, Copy)]
pub struct CutTriangle {
    pub points_m: [[f64; 3]; 3],
    pub translations_m: [[f64; 3]; 3],
}

#[derive(Debug)]
pub struct CutTransfer {
    pub translations_m: Vec<[f64; 3]>,
    pub largest_gap_m: f64,
    pub largest_mismatch_m: f64,
}

pub fn transfer_cut(
    faces: &[CutTriangle],
    cut: &[[f64; 3]],
    tolerance_m: f64,
) -> Result<CutTransfer, SolveError> {
    if faces.is_empty()
        || cut.is_empty()
        || faces.len().saturating_mul(cut.len()) > 10_000_000
        || !tolerance_m.is_finite()
        || tolerance_m <= 0.
        || cut.iter().flatten().any(|x| !x.is_finite())
    {
        return Err(SolveError::InvalidMesh("Choose a nonempty finite cut within ten million point and face pairs and a positive gap tolerance.".into()));
    }
    let mut translations_m = Vec::with_capacity(cut.len());
    let mut largest_gap_m: f64 = 0.;
    let mut largest_mismatch_m: f64 = 0.;
    for (index, &point) in cut.iter().enumerate() {
        let mut nearest = None;
        for face in faces {
            let [a, b, c] = face.points_m;
            let [u, v, w] = face.translations_m;
            let ab = subtract(b, a);
            let ac = subtract(c, a);
            let ap = subtract(point, a);
            let normal = cross(ab, ac);
            let square = dot(normal, normal);
            if square <= 1e-24 * dot(ab, ab) * dot(ac, ac)
                || !square.is_finite()
                || face.translations_m.iter().flatten().any(|x| !x.is_finite())
            {
                return Err(SolveError::InvalidMesh(
                    "Replace the degenerate cut triangle or missing displacement field.".into(),
                ));
            }
            let r = dot(cross(ap, ac), normal) / square;
            let s = dot(cross(ab, ap), normal) / square;
            let gap = dot(ap, normal).abs() / square.sqrt();
            if ![r, s, gap].iter().all(|x| x.is_finite())
                || r.min(s).min(1. - r - s) < -1e-9
                || gap > tolerance_m
            {
                continue;
            }
            let projected = add(scale(u, 1. - r - s), add(scale(v, r), scale(w, s)));
            if let Some((_, previous)) = nearest {
                largest_mismatch_m = largest_mismatch_m.max(norm(subtract(previous, projected)));
                if largest_mismatch_m > 1e-9 {
                    return Err(SolveError::InvalidMesh(format!(
                        "Two parent faces give different motions at cut node {}. Select one continuous side of the interface.",
                        index + 1
                    )));
                }
            }
            if nearest.is_none_or(|(distance, _)| gap < distance) {
                nearest = Some((gap, projected))
            }
        }
        let (gap, value) = nearest.ok_or_else(|| {
            SolveError::InvalidMesh(format!(
                "Cut node {} falls beyond the parent surface. Move the cut into the coarse model.",
                index + 1
            ))
        })?;
        largest_gap_m = largest_gap_m.max(gap);
        translations_m.push(value);
    }
    Ok(CutTransfer {
        translations_m,
        largest_gap_m,
        largest_mismatch_m,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rigid_rotation_and_discontinuous_cut() {
        let face = CutTriangle {
            points_m: [[0.; 3], [1., 0., 0.], [0., 1., 0.]],
            translations_m: [[0.; 3], [0., 0.001, 0.], [-0.001, 0., 0.]],
        };
        let cut = [[0.25, 0.5, 1e-8]];
        let transfer = transfer_cut(&[face], &cut, 1e-7).unwrap();
        assert_eq!(transfer.translations_m[0], [-0.0005, 0.00025, 0.]);
        assert!(transfer_cut(&[face], &cut, 1e-9).is_err());
        assert!(transfer_cut(&[face], &[[1., 1., 0.]], 1e-7).is_err());
        assert!(
            transfer_cut(
                &[
                    face,
                    CutTriangle {
                        translations_m: [[0.; 3]; 3],
                        ..face
                    }
                ],
                &cut,
                1e-7
            )
            .is_err()
        );
    }
}

#[derive(Debug, serde::Serialize)]
pub struct CondensedPart {
    pub boundary: Vec<usize>,
    pub stiffness_n_per_m: Vec<Vec<f64>>,
    pub force_n: Vec<f64>,
    retained: Vec<usize>,
    recovery: Vec<Vec<f64>>,
}

impl CondensedPart {
    pub fn reduce(
        stiffness: &[Vec<f64>],
        force: &[f64],
        boundary: &[usize],
    ) -> Result<Self, SolveError> {
        let n = force.len();
        let bad = || {
            SolveError::InvalidCase("Use a finite symmetric stiffness matrix with up to 512 degrees of freedom and distinct retained indices. Restrain any free interior modes.".into())
        };
        if !(2..=512).contains(&n)
            || stiffness.len() != n
            || boundary.is_empty()
            || boundary.len() >= n
            || force.iter().any(|x| !x.is_finite())
            || stiffness
                .iter()
                .any(|row| row.len() != n || row.iter().any(|v| !v.is_finite()))
        {
            return Err(bad());
        }
        let mut keep = vec![false; n];
        for &id in boundary {
            if id >= n || keep[id] {
                return Err(bad());
            }
            keep[id] = true;
        }
        let retained: Vec<_> = (0..n).filter(|&id| !keep[id]).collect();
        let mut matrix = stiffness.to_vec();
        for (i, row) in matrix.iter_mut().enumerate() {
            for (j, &v) in row.iter().enumerate() {
                if (v - stiffness[j][i]).abs() > 1e-10 * v.abs().max(stiffness[j][i].abs()).max(1.)
                {
                    return Err(bad());
                }
            }
            row.push(force[i]);
        }
        for &id in &retained {
            let pivot = matrix[id][id];
            if pivot <= 0. || !pivot.is_finite() {
                return Err(bad());
            }
            for value in &mut matrix[id] {
                *value /= pivot
            }
            let normalized = matrix[id].clone();
            for (i, row) in matrix.iter_mut().enumerate() {
                if i == id {
                    continue;
                }
                let factor = row[id];
                for (x, &v) in row.iter_mut().zip(&normalized) {
                    *x -= factor * v
                }
            }
        }
        if matrix.iter().flatten().any(|v| !v.is_finite()) {
            return Err(bad());
        }
        let stiffness_n_per_m = boundary
            .iter()
            .map(|&i| boundary.iter().map(|&j| matrix[i][j]).collect())
            .collect();
        let force_n = boundary.iter().map(|&i| matrix[i][n]).collect();
        let recovery = retained
            .iter()
            .map(|&i| {
                boundary
                    .iter()
                    .map(|&j| -matrix[i][j])
                    .chain([matrix[i][n]])
                    .collect()
            })
            .collect();
        Ok(Self {
            boundary: boundary.to_vec(),
            stiffness_n_per_m,
            force_n,
            retained,
            recovery,
        })
    }

    pub fn recover(&self, values: &[f64]) -> Result<Vec<f64>, SolveError> {
        if values.len() != self.boundary.len() || values.iter().any(|v| !v.is_finite()) {
            return Err(SolveError::InvalidCase(
                "Supply one displacement for every retained degree of freedom.".into(),
            ));
        }
        let mut full = vec![0.; values.len() + self.retained.len()];
        for (&i, &v) in self.boundary.iter().zip(values) {
            full[i] = v
        }
        for (&i, row) in self.retained.iter().zip(&self.recovery) {
            full[i] = row[values.len()] + row.iter().zip(values).map(|(a, b)| a * b).sum::<f64>();
        }
        Ok(full)
    }
}

#[cfg(test)]
mod condensation_tests {
    use super::*;
    #[test]
    fn two_springs_and_an_internal_force() {
        let matrix = [vec![2., -2., 0.], vec![-2., 4., -2.], vec![0., -2., 2.]];
        let part = CondensedPart::reduce(&matrix, &[0., 4., 0.], &[0, 2]).unwrap();
        assert_eq!(part.stiffness_n_per_m, [vec![1., -1.], vec![-1., 1.]]);
        assert_eq!(part.force_n, [2., 2.]);
        assert_eq!(part.recover(&[0., 2.]).unwrap(), [0., 2., 2.]);
        assert!(CondensedPart::reduce(&matrix, &[0.; 3], &[1, 1]).is_err());
    }
}

impl CutTransfer {
    pub fn boundary_records(&self, cut_ids: &[usize]) -> Result<String, SolveError> {
        use std::fmt::Write;
        if cut_ids.len() != self.translations_m.len()
            || cut_ids.is_empty()
            || cut_ids
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != cut_ids.len()
            || cut_ids.iter().any(|&i| i >= 99999999)
        {
            return Err(SolveError::InvalidMesh(
                "Match every transferred motion to one distinct cut node.".into(),
            ));
        }
        let mut text = String::from("*BOUNDARY\n");
        for (&id, motion) in cut_ids.iter().zip(&self.translations_m) {
            for (axis, &u) in motion.iter().enumerate() {
                if !u.is_finite() {
                    return Err(SolveError::InvalidCase(
                        "Check the global displacement field for missing values.".into(),
                    ));
                }
                writeln!(text, "{},{1},{1},{u:.11e}", id + 1, axis + 1).unwrap()
            }
        }
        Ok(text)
    }
}

impl CondensedPart {
    pub fn assemble(
        &self,
        global: &mut [Vec<f64>],
        rhs: &mut [f64],
        interface: &[usize],
    ) -> Result<(), SolveError> {
        let n = rhs.len();
        let invalid = || {
            SolveError::InvalidMesh("Match a finite square receiving system to distinct interface degrees of freedom in the declared order.".into())
        };
        if global.len() != n
            || interface.len() != self.boundary.len()
            || global.iter().any(|r| r.len() != n)
            || interface.iter().any(|&i| i >= n)
            || interface
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != interface.len()
        {
            return Err(invalid());
        }
        let mut rows = Vec::new();
        for (i, &a) in interface.iter().enumerate() {
            let force = rhs[a] + self.force_n[i];
            let values = interface
                .iter()
                .enumerate()
                .map(|(j, &b)| global[a][b] + self.stiffness_n_per_m[i][j])
                .collect::<Vec<_>>();
            if !force.is_finite() || values.iter().any(|v| !v.is_finite()) {
                return Err(invalid());
            }
            rows.push((force, values))
        }
        for (&a, (force, row)) in interface.iter().zip(rows) {
            rhs[a] = force;
            for (&b, value) in interface.iter().zip(row) {
                global[a][b] = value
            }
        }
        Ok(())
    }
}
