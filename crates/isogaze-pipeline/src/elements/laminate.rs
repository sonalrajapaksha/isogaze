use crate::SolveError;
use serde::{Deserialize, Serialize};

type Triple = [f64; 3];
type Matrix = [[f64; 3]; 3];

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ply {
    pub thickness_m: f64,
    pub angle_deg: f64,
    pub e1_pa: f64,
    pub e2_pa: f64,
    pub g12_pa: f64,
    pub nu12: f64,
    pub xt_pa: f64,
    pub xc_pa: f64,
    pub yt_pa: f64,
    pub yc_pa: f64,
    pub shear_pa: f64,
    pub interaction: f64,
}

#[derive(Debug, Serialize)]
pub struct PlyPoint {
    pub ply: usize,
    pub z_m: f64,
    pub stress_12_pa: Triple,
    pub maximum_stress: f64,
    pub tsai_hill: f64,
    pub tsai_wu: f64,
    pub hashin_fibre: f64,
    pub hashin_matrix: f64,
}

#[derive(Debug, Serialize)]
pub struct LaminateResponse {
    pub mid_strain: Triple,
    pub curvature_per_m: Triple,
    pub points: Vec<PlyPoint>,
    pub first_failure_factor: Option<f64>,
}

impl Ply {
    fn stiffness(&self) -> Result<Matrix, SolveError> {
        let divisor = 1. - self.nu12 * self.nu12 * self.e2_pa / self.e1_pa;
        if [
            self.thickness_m,
            self.e1_pa,
            self.e2_pa,
            self.g12_pa,
            self.xt_pa,
            self.xc_pa,
            self.yt_pa,
            self.yc_pa,
            self.shear_pa,
        ]
        .into_iter()
        .any(|v| !v.is_finite() || v <= 0.)
            || !self.angle_deg.is_finite()
            || self.angle_deg.abs() > 360.
            || !self.interaction.is_finite()
            || self.interaction.abs() >= 1.
            || !divisor.is_finite()
            || divisor <= 1e-10
        {
            return Err(SolveError::InvalidCase("Give each ply positive stiffnesses, strengths and thickness, a stable Poisson ratio, an angle within one turn and a normalized interaction strictly between −1 and 1.".into()));
        }
        let q12 = self.nu12 * self.e2_pa / divisor;
        Ok([
            [self.e1_pa / divisor, q12, 0.],
            [q12, self.e2_pa / divisor, 0.],
            [0., 0., self.g12_pa],
        ])
    }

    fn transform(&self) -> Matrix {
        let (s, c) = self.angle_deg.to_radians().sin_cos();
        [
            [c * c, s * s, c * s],
            [s * s, c * c, -c * s],
            [-2. * c * s, 2. * c * s, c * c - s * s],
        ]
    }

    fn recover(&self, ply: usize, z_m: f64, stress: Triple) -> PlyPoint {
        let [x, y, t] = stress;
        let a = if x >= 0. { self.xt_pa } else { self.xc_pa };
        let b = if y >= 0. { self.yt_pa } else { self.yc_pa };
        let shear = (t / self.shear_pa).powi(2);
        let maximum_stress = (x / a).abs().max((y / b).abs()).max(shear.sqrt());
        let tsai_hill = (x / a).powi(2) + (y / b).powi(2) - x * y / a.powi(2) + shear;
        let f11 = 1. / (self.xt_pa * self.xc_pa);
        let f22 = 1. / (self.yt_pa * self.yc_pa);
        let tsai_wu = x * (1. / self.xt_pa - 1. / self.xc_pa)
            + y * (1. / self.yt_pa - 1. / self.yc_pa)
            + x * x * f11
            + y * y * f22
            + 2. * self.interaction * (f11 * f22).sqrt() * x * y
            + shear;
        let hashin_fibre = (x / a).powi(2) + if x >= 0. { shear } else { 0. };
        let hashin_matrix = if y >= 0. {
            (y / b).powi(2) + shear
        } else {
            (y / (2. * self.shear_pa)).powi(2)
                + ((b / (2. * self.shear_pa)).powi(2) - 1.) * y / b
                + shear
        };
        PlyPoint {
            ply,
            z_m,
            stress_12_pa: stress,
            maximum_stress,
            tsai_hill,
            tsai_wu,
            hashin_fibre,
            hashin_matrix,
        }
    }
}

fn product(matrix: Matrix, vector: Triple) -> Triple {
    matrix.map(|row| crate::geometry::dot(row, vector))
}

fn equilibrium(mut rows: [[f64; 7]; 6]) -> Result<[f64; 6], SolveError> {
    let invalid = || {
        SolveError::InvalidCase(
            "The laminate stiffness is singular or out of range. Check ply thickness and axes."
                .into(),
        )
    };
    for i in 0..6 {
        let pivot = (i..6)
            .max_by(|&a, &b| rows[a][i].abs().total_cmp(&rows[b][i].abs()))
            .unwrap();
        rows.swap(i, pivot);
        let divisor = rows[i][i];
        if !divisor.is_finite() || divisor == 0. {
            return Err(invalid());
        }
        for entry in &mut rows[i] {
            *entry /= divisor
        }
        let normalized = rows[i];
        for (j, row) in rows.iter_mut().enumerate() {
            if i != j {
                let factor = row[i];
                for (entry, unit) in row.iter_mut().zip(normalized) {
                    *entry -= factor * unit
                }
            }
        }
    }
    let solution = rows.map(|row| row[6]);
    if solution.iter().any(|v| !v.is_finite()) {
        return Err(invalid());
    }
    Ok(solution)
}

pub fn laminate_response(
    plies: &[Ply],
    force_n_per_m: Triple,
    moment_n: Triple,
) -> Result<LaminateResponse, SolveError> {
    if !(1..=256).contains(&plies.len())
        || force_n_per_m
            .iter()
            .chain(&moment_n)
            .any(|v| !v.is_finite())
    {
        return Err(SolveError::InvalidCase(
            "Choose 1 to 256 plies and finite forces and moments per unit width.".into(),
        ));
    }
    let h = plies.iter().map(|p| p.thickness_m).sum::<f64>();
    let mut z = -h / 2.;
    let mut rows = [[0.; 7]; 6];
    let mut layers = Vec::new();
    for ply in plies {
        let q = ply.stiffness()?;
        let transform = ply.transform();
        let top = z + ply.thickness_m;
        let weights = [
            top - z,
            (top * top - z * z) / 2.,
            (top.powi(3) - z.powi(3)) / 3.,
        ];
        for (i, row) in rows.iter_mut().enumerate() {
            for (j, entry) in row[..6].iter_mut().enumerate() {
                let column = |k: usize| transform.map(|r| r[k % 3]);
                *entry +=
                    crate::geometry::dot(column(i), product(q, column(j))) * weights[i / 3 + j / 3];
            }
        }
        layers.push((z, top, q, transform));
        z = top;
    }
    for (row, load) in rows
        .iter_mut()
        .zip(force_n_per_m.into_iter().chain(moment_n))
    {
        row[6] = load
    }
    let answer = equilibrium(rows)?;
    let mid_strain = [answer[0], answer[1], answer[2]];
    let curvature_per_m = [answer[3], answer[4], answer[5]];
    let mut points = Vec::new();
    let mut first_failure_factor = None::<f64>;
    for (index, (ply, (bottom, top, q, transform))) in plies.iter().zip(layers).enumerate() {
        for position in [bottom, (bottom + top) / 2., top] {
            let strain = std::array::from_fn(|i| mid_strain[i] + position * curvature_per_m[i]);
            let stress = product(q, product(transform, strain));
            let point = ply.recover(index, position, stress);
            if ![
                point.maximum_stress,
                point.tsai_hill,
                point.tsai_wu,
                point.hashin_fibre,
                point.hashin_matrix,
            ]
            .iter()
            .all(|x| x.is_finite())
            {
                return Err(SolveError::InvalidCase(
                    "Scale the laminate load or stiffness to finite stresses.".into(),
                ));
            }
            if point.maximum_stress > 0. {
                let mut low = 0.;
                let mut high = 1. / point.maximum_stress;
                for _ in 0..60 {
                    let factor = (low + high) * 0.5;
                    let trial = ply.recover(index, position, stress.map(|v| factor * v));
                    if trial
                        .tsai_hill
                        .max(trial.tsai_wu)
                        .max(trial.hashin_fibre)
                        .max(trial.hashin_matrix)
                        >= 1.
                    {
                        high = factor
                    } else {
                        low = factor
                    }
                }
                first_failure_factor =
                    Some(first_failure_factor.map_or(high, |prior| prior.min(high)))
            }
            points.push(point);
        }
    }
    Ok(LaminateResponse {
        mid_strain,
        curvature_per_m,
        points,
        first_failure_factor,
    })
}

pub(super) fn composite_section(
    plies: &[Ply],
    thickness: f64,
    offset: f64,
) -> Result<String, SolveError> {
    use std::fmt::Write;
    let total = plies.iter().map(|p| p.thickness_m).sum::<f64>();
    if (total - thickness).abs() > thickness * 1e-9 {
        return Err(SolveError::InvalidCase("The ply thicknesses must add up to the shell thickness. Check the stack from bottom to top.".into()));
    }
    let mut deck = String::new();
    let mut section = format!("*SHELL SECTION,ELSET=PART,COMPOSITE,OFFSET={offset}\n");
    for (index, ply) in plies.iter().enumerate() {
        ply.stiffness()?;
        let (s, c) = ply.angle_deg.to_radians().sin_cos();
        writeln!(
            deck,
            "*ORIENTATION,NAME=DIR{index}\n{c:.10e},{s:.10e},0.,{:.10e},{c:.10e},0.",
            -s
        )
        .unwrap();
        writeln!(deck,"*MATERIAL,NAME=PLY{index}\n*ELASTIC,TYPE=ENGINEERING CONSTANTS\n{:.10e},{:.10e},{:.10e},{:.10e},{:.10e},0.,{:.10e},{:.10e}\n{:.10e}",ply.e1_pa,ply.e2_pa,ply.e2_pa,ply.nu12,ply.nu12,ply.g12_pa,ply.g12_pa,ply.g12_pa).unwrap();
        writeln!(section, "{:.10e},,PLY{index},DIR{index}", ply.thickness_m).unwrap();
    }
    deck.push_str(&section);
    Ok(deck)
}

#[cfg(test)]
mod tests {
    #[test]
    fn cross_ply_deck() {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/capabilities/layered-composites/ply-3/case.json");
        let case = crate::GeneralCase::parse(&std::fs::read(directory).unwrap()).unwrap();
        let mesh = crate::ReducedMesh::Shell {
            points_m: vec![[0., 0., 0.], [1., 0., 0.], [1., 0.1, 0.], [0., 0.1, 0.]],
            quads: vec![[0, 1, 2, 3]],
            thickness_m: 0.01,
        };
        let regions = std::collections::BTreeMap::from([
            ("x_min".into(), vec![0, 3]),
            ("x_max".into(), vec![1, 2]),
        ]);
        let deck = mesh.static_deck(&case, &regions).unwrap();
        assert!(deck.contains("1,1,2,3,4,5,6,7,8"));
        assert_eq!(deck.matches("*ORIENTATION").count(), 4);
        let solution =
            laminate_response(&case.bodies()[0].plies, [10000., 0., 0.], [0.; 3]).unwrap();
        assert!((solution.mid_strain[0] - 10000. / 550e6).abs() < 1e-13);
    }

    use super::*;

    #[test]
    fn laminate_patch_loads() {
        let ply = Ply {
            thickness_m: 0.001,
            angle_deg: 0.,
            e1_pa: 100e9,
            e2_pa: 10e9,
            g12_pa: 5e9,
            nu12: 0.25,
            xt_pa: 1e9,
            xc_pa: 0.5e9,
            yt_pa: 50e6,
            yc_pa: 100e6,
            shear_pa: 60e6,
            interaction: -0.5,
        };
        for (angle, axis, load, factor) in [
            (0., 0, 1e5, 10.),
            (0., 0, -1e5, 5.),
            (90., 0, 1e4, 5.),
            (0., 1, -1e4, 10.),
            (0., 2, 1e4, 6.),
        ] {
            let mut force = [0.; 3];
            force[axis] = load;
            let response = laminate_response(
                &[Ply {
                    angle_deg: angle,
                    ..ply
                }],
                force,
                [0.; 3],
            )
            .unwrap();
            assert!((response.first_failure_factor.unwrap() - factor).abs() < 1e-9);
        }
        let bending = laminate_response(&[ply, ply], [0.; 3], [1., 0., 0.]).unwrap();
        assert!((bending.points[0].stress_12_pa[0] + 1.5e6).abs() < 1e-6);
        assert!(bending.points[2].stress_12_pa[0].abs() < 1e-6);
        assert!((bending.points[5].stress_12_pa[0] - 1.5e6).abs() < 1e-6);
        assert!(
            laminate_response(
                &[Ply {
                    interaction: 1.,
                    ..ply
                }],
                [0.; 3],
                [0.; 3]
            )
            .is_err()
        );
    }
}
