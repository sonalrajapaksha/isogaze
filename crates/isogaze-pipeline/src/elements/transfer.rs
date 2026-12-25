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
