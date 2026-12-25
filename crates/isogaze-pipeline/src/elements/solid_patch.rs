use crate::{SolveError, geometry::*};

#[derive(Debug)]
pub struct SolidPatchCheck {
    pub largest_strain_error: f64,
    pub strain_energy_j: f64,
    pub volumetric_fraction: f64,
}

pub fn solid_patch_check(
    points_m: &[Vector],
    displacements_m: &[Vector],
    cells: &[[usize; 4]],
    expected: [f64; 6],
    young_pa: f64,
    poisson: f64,
) -> Result<SolidPatchCheck, SolveError> {
    let invalid = || {
        SolveError::InvalidMesh("Use a nonempty set of positive tetrahedra with finite nodal displacements and a stable elastic material.".into())
    };
    if points_m.len() != displacements_m.len()
        || cells.is_empty()
        || !young_pa.is_finite()
        || young_pa <= 0.
        || !(-1. < poisson && poisson < 0.5)
        || expected.iter().any(|x| !x.is_finite())
        || points_m
            .iter()
            .chain(displacements_m)
            .flatten()
            .any(|x| !x.is_finite())
    {
        return Err(invalid());
    }
    let bulk = young_pa / (3. * (1. - 2. * poisson));
    let shear = young_pa / (2. * (1. + poisson));
    let mut largest_strain_error: f64 = 0.;
    let mut strain_energy_j = 0.;
    let mut dilation = 0.;
    for &[a, b, c, d] in cells {
        if [a, b, c, d].iter().any(|&id| id >= points_m.len()) {
            return Err(invalid());
        }
        let [x, y, z] = [b, c, d].map(|i| subtract(points_m[i], points_m[a]));
        let volume6 = dot(x, cross(y, z));
        if !volume6.is_finite() || volume6 <= 1e-12 * norm(x) * norm(y) * norm(z) {
            return Err(invalid());
        }
        let gradients = [cross(y, z), cross(z, x), cross(x, y)].map(|v| scale(v, 1. / volume6));
        let mut gradient = [[0.; 3]; 3];
        for (id, direction) in [b, c, d].into_iter().zip(gradients) {
            let change = subtract(displacements_m[id], displacements_m[a]);
            for (row, delta) in gradient.iter_mut().zip(change) {
                *row = add(*row, scale(direction, delta))
            }
        }
        let [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]] = gradient;
        let strain = [xx, yy, zz, xy + yx, xz + zx, yz + zy];
        for (actual, target) in strain.into_iter().zip(expected) {
            largest_strain_error = largest_strain_error.max((actual - target).abs())
        }
        let trace = xx + yy + zz;
        let hydro = 0.5 * bulk * trace * trace;
        let deviator = [xx, yy, zz]
            .map(|v| (v - trace / 3.).powi(2))
            .iter()
            .sum::<f64>()
            + 0.5 * dot([xy + yx, xz + zx, yz + zy], [xy + yx, xz + zx, yz + zy]);
        dilation += hydro * volume6 / 6.;
        strain_energy_j += (hydro + shear * deviator) * volume6 / 6.;
    }
    if !strain_energy_j.is_finite() {
        return Err(invalid());
    }
    Ok(SolidPatchCheck {
        largest_strain_error,
        strain_energy_j,
        volumetric_fraction: if strain_energy_j == 0. {
            0.
        } else {
            dilation / strain_energy_j
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affine_patch_and_near_incompressibility() {
        let points = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let cells = [[0, 1, 2, 3]];
        for axis in 0..6 {
            let mut expected = [0.; 6];
            expected[axis] = 0.001;
            let (i, j) = [(0, 0), (1, 1), (2, 2), (0, 1), (0, 2), (1, 2)][axis];
            let field = points.map(|x| {
                let mut u = [0.; 3];
                u[i] = x[j] * 0.001;
                u
            });
            let check = solid_patch_check(&points, &field, &cells, expected, 1e9, 0.).unwrap();
            assert!(check.largest_strain_error < 1e-12);
            let target = if i == j { 1e3 / 12. } else { 1e3 / 24. };
            assert!((check.strain_energy_j - target).abs() < 1e-9);
        }
        let field = points.map(|[x, y, _]| [0.001 * x, -0.001 * y, 0.]);
        let check = solid_patch_check(
            &points,
            &field,
            &cells,
            [0.001, -0.001, 0., 0., 0., 0.],
            1e9,
            0.49999,
        )
        .unwrap();
        assert_eq!(check.volumetric_fraction, 0.);
        let mut locked = field;
        locked[3][2] = 0.0001;
        assert!(
            solid_patch_check(&points, &locked, &cells, [0.; 6], 1e9, 0.49999)
                .unwrap()
                .volumetric_fraction
                > 0.95
        );
        assert!(solid_patch_check(&points, &field, &[[0, 2, 1, 3]], [0.; 6], 1e9, 0.).is_err());
    }
}
