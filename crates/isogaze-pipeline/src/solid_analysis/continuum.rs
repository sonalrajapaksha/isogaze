use crate::{CaseError, general::ContinuumLaw};

fn extremes([xx, yy, zz, xy, yz, zx]: [f64; 6]) -> (f64, f64) {
    let p = (xx + yy + zz) / 3.;
    let [a, b, c] = [xx - p, yy - p, zz - p];
    let radius = ((a * a + b * b + c * c + 2. * (xy * xy + yz * yz + zx * zx)) / 6.).sqrt();
    if radius == 0. {
        return (p, p);
    }
    let determinant = a * b * c + 2. * xy * yz * zx - a * yz * yz - b * zx * zx - c * xy * xy;
    let angle = (determinant / (2. * radius.powi(3))).clamp(-1., 1.).acos() / 3.;
    let root = |angle: f64| p + 2. * radius * angle.cos();
    (root(angle + std::f64::consts::TAU / 3.), root(angle))
}

pub(super) fn index(stress: [f64; 6], law: ContinuumLaw) -> Result<f64, CaseError> {
    let refuse = |detail: &str| CaseError::UnsupportedAnalysis(detail.into());
    let (minimum, maximum) = extremes(stress);
    let (cohesion, angle, pressure) = match law {
        ContinuumLaw::Concrete {
            tension_pa,
            compression_pa,
        } => {
            return Ok((maximum / tension_pa).max(-minimum / compression_pa));
        }
        ContinuumLaw::Soil {
            cohesion_pa,
            friction_deg,
        } => (cohesion_pa, friction_deg, 0.),
        ContinuumLaw::Porous {
            cohesion_pa,
            friction_deg,
            biot,
            pore_pressure_pa,
        } => (cohesion_pa, friction_deg, biot * pore_pressure_pa),
    };
    let confinement = -maximum - pressure;
    if confinement < -1e-5 * cohesion {
        return Err(refuse(
            "Effective confinement is tensile. Check pore pressure and supports or choose a tensile cutoff law.",
        ));
    }
    let angle = angle.to_radians();
    let resistance =
        2. * cohesion * angle.cos() + (-(minimum + maximum) - 2. * pressure) * angle.sin();
    if resistance <= 0. || !resistance.is_finite() {
        return Err(refuse(
            "The effective Mohr circle has no positive shear resistance. Check the cohesion and pore pressure.",
        ));
    }
    Ok((maximum - minimum) / resistance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_preserves_the_principal_bounds() {
        let (low, high) = extremes([2., 2., 2., 3., 0., 0.]);
        assert!((low + 1.).abs() < 1e-12);
        assert!((high - 5.).abs() < 1e-12);
    }

    #[test]
    fn pore_pressure_reduces_frictional_resistance() {
        let stress = [-10., -5., -5., 0., 0., 0.];
        let wet = |pressure| {
            index(
                stress,
                ContinuumLaw::Porous {
                    cohesion_pa: 2.,
                    friction_deg: 30.,
                    biot: 1.,
                    pore_pressure_pa: pressure,
                },
            )
        };
        assert!(wet(4.).unwrap() > wet(0.).unwrap());
        assert!(wet(6.).is_err());
    }
}
