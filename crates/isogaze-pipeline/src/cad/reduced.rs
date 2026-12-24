use super::{GeometryDocument, SizePlan};
use crate::SolveError;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub enum ReducedMesh {
    Sheet {
        points_m: Vec<[f64; 3]>,
        triangles: Vec<[usize; 3]>,
        skins: Vec<[super::FaceId; 2]>,
        thickness_m: f64,
    },
    Shell {
        points_m: Vec<[f64; 3]>,
        quads: Vec<[usize; 4]>,
        thickness_m: f64,
    },
    Beam {
        points_m: Vec<[f64; 3]>,
        segments: Vec<[usize; 2]>,
        section_m: [f64; 2],
    },
}

impl ReducedMesh {
    pub fn require_solver(&self) -> Result<(), SolveError> {
        Err(SolveError::Unsupported(
            match self {
                Self::Shell { .. } | Self::Sheet { .. } => {
                    "The static connector has no shell formulation. Use solid elements."
                }
                Self::Beam { .. } => {
                    "The static connector has no beam formulation. Use solid elements."
                }
            }
            .into(),
        ))
    }
}

impl GeometryDocument {
    pub fn reduce_block(&self, plan: &SizePlan, budget: u64) -> Result<ReducedMesh, SolveError> {
        let block = self
            .sweep_block(plan, u64::MAX)?
            .block
            .ok_or_else(|| SolveError::InvalidMesh("Block sweep is missing".into()))?;
        let mut axes = [0, 1, 2];
        axes.sort_by(|&a, &b| block.size_m[a].total_cmp(&block.size_m[b]));
        let [thin, mid, long] = axes;
        let [a, b, c] = axes.map(|axis| block.size_m[axis]);
        let centre = std::array::from_fn(|i| block.origin_m[i] + block.size_m[i] / 2.);
        let count = |length: f64| (length / plan.maximum_size_m).ceil() as usize;
        let n = count(c);
        let enough = |cells: usize| {
            if cells as u64 > budget || cells > crate::mesh_budget::ENTRIES as usize / 8 {
                Err(SolveError::InvalidMesh(format!(
                    "Reduced mesh needs {cells} cells and exceeds the budget"
                )))
            } else {
                Ok(())
            }
        };
        if c >= 10. * b && b < 10. * a {
            enough(n)?;
            let points_m = (0..=n)
                .map(|i| {
                    let mut p = centre;
                    p[long] = block.origin_m[long] + c * (i as f64 / n as f64);
                    p
                })
                .collect();
            return Ok(ReducedMesh::Beam {
                points_m,
                segments: (0..n).map(|i| [i, i + 1]).collect(),
                section_m: [a, b],
            });
        }
        if b < 10. * a || c >= 10. * b {
            return Err(SolveError::Unsupported("A unique reduction needs one thin dimension or one long dimension at a ratio of at least ten".into()));
        }
        let m = count(b);
        enough(
            m.checked_mul(n)
                .ok_or_else(|| SolveError::InvalidMesh("Shell cell count overflow".into()))?,
        )?;
        let mut points_m = Vec::new();
        let mut quads = Vec::new();
        for j in 0..=m {
            for i in 0..=n {
                let mut p = centre;
                p[long] = block.origin_m[long] + c * (i as f64 / n as f64);
                p[mid] = block.origin_m[mid] + b * (j as f64 / m as f64);
                p[thin] = centre[thin];
                points_m.push(p);
                if i < n && j < m {
                    let k = j * (n + 1) + i;
                    quads.push([k, k + 1, k + n + 2, k + n + 1]);
                }
            }
        }
        Ok(ReducedMesh::Shell {
            points_m,
            quads,
            thickness_m: a,
        })
    }
}
