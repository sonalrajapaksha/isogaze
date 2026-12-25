use crate::{SolveError, geometry::*};

#[derive(Debug, Clone, Copy)]
pub struct SolidPatch {
    pub reference_m: Vector,
    pub nodes_m: [Vector; 3],
}

impl SolidPatch {
    fn arms(&self) -> Result<[Vector; 3], SolveError> {
        let [a, b, c] = self.nodes_m;
        let u = subtract(b, a);
        let v = subtract(c, a);
        let area = norm(cross(u, v));
        if self
            .nodes_m
            .iter()
            .flatten()
            .chain(&self.reference_m)
            .any(|x| !x.is_finite())
            || !area.is_finite()
            || area <= 1e-8 * norm(u) * norm(v)
        {
            return Err(SolveError::InvalidMesh("Select three distinct non-collinear solid face nodes to transfer section rotation.".into()));
        }
        Ok(self.nodes_m.map(|x| subtract(x, self.reference_m)))
    }

    pub fn rigid_motion(
        &self,
        translation_m: Vector,
        rotation_rad: Vector,
    ) -> Result<[Vector; 3], SolveError> {
        if translation_m
            .iter()
            .chain(&rotation_rad)
            .any(|x| !x.is_finite())
        {
            return Err(SolveError::InvalidCase(
                "Enter finite support translations and small rotations.".into(),
            ));
        }
        Ok(self
            .arms()?
            .map(|arm| add(translation_m, cross(rotation_rad, arm))))
    }

    pub fn resultant(&self, forces_n: [Vector; 3]) -> Result<(Vector, Vector), SolveError> {
        if forces_n.iter().flatten().any(|x| !x.is_finite()) {
            return Err(SolveError::InvalidCase(
                "Supply finite nodal forces on one side of the cut.".into(),
            ));
        }
        let mut total = [0.; 3];
        let mut moment = [0.; 3];
        for (arm, force) in self.arms()?.into_iter().zip(forces_n) {
            total = add(total, force);
            moment = add(moment, cross(arm, force));
        }
        Ok((total, moment))
    }

    pub fn equations(&self, master: usize, slaves: [usize; 3]) -> Result<String, SolveError> {
        use std::fmt::Write;
        let mut deck = String::new();
        let mut ids = std::collections::BTreeSet::from([master]);
        if master > 99999999 || slaves.iter().any(|&i| i > 99999999 || !ids.insert(i)) {
            return Err(SolveError::InvalidMesh(
                "Choose distinct section and solid nodes in the mesh.".into(),
            ));
        }
        for (arm, node) in self.arms()?.into_iter().zip(slaves) {
            for axis in 0..3 {
                let mut terms = vec![
                    format!("{},{},1.", node + 1, axis + 1),
                    format!("{},{},-1.", master + 1, axis + 1),
                ];
                for rotation in 0..3 {
                    let mut basis = [0.; 3];
                    basis[rotation] = 1.;
                    let coefficient = -cross(basis, arm)[axis];
                    if coefficient != 0. {
                        terms.push(format!(
                            "{},{},{coefficient:.10e}",
                            master + 1,
                            rotation + 4
                        ))
                    }
                }
                writeln!(deck, "*EQUATION\n{}\n{}", terms.len(), terms.join(",")).unwrap()
            }
        }
        Ok(deck)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eccentric_patch_preserves_virtual_work() {
        let patch = SolidPatch {
            reference_m: [0., 0., 0.1],
            nodes_m: [[0.; 3], [1., 0., 0.], [0., 1., 0.]],
        };
        let forces = [[3., 4., 0.], [0., 0., 10.], [1., 0., 0.]];
        let (force, moment) = patch.resultant(forces).unwrap();
        assert_eq!(force, [4., 4., 10.]);
        assert_eq!(moment, [0.4, -10.4, -1.]);
        let translation = [0.001, 0., 0.002];
        let rotation = [0., 0.01, 0.02];
        let work = patch
            .rigid_motion(translation, rotation)
            .unwrap()
            .into_iter()
            .zip(forces)
            .map(|(u, f)| dot(u, f))
            .sum::<f64>();
        assert!((work - dot(translation, force) - dot(rotation, moment)).abs() < 1e-12);
        assert_eq!(
            patch
                .equations(3, [0, 1, 2])
                .unwrap()
                .matches("*EQUATION")
                .count(),
            9
        );
        assert!(patch.equations(0, [0, 1, 2]).is_err());
    }
}
