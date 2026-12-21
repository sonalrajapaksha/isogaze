#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PatchMassBalance {
    pub inward: f64,
    pub outward: f64,
    pub net_outward: f64,
}

pub fn surface_integral(faces: impl IntoIterator<Item = (f64, f64)>) -> Option<f64> {
    let mut faces = faces.into_iter().peekable();
    faces.peek()?;
    let mut sum = CompensatedSum::default();
    for (area, density) in faces {
        if area <= 0.0 || !area.is_finite() || !density.is_finite() {
            return None;
        }
        sum.add(area * density);
    }
    sum.finite_total()
}

pub fn patch_mass_balance(rates: impl IntoIterator<Item = f64>) -> Option<PatchMassBalance> {
    let mut rates = rates.into_iter().peekable();
    rates.peek()?;
    let mut inward = CompensatedSum::default();
    let mut outward = CompensatedSum::default();
    let mut net = CompensatedSum::default();
    for rate in rates {
        if !rate.is_finite() {
            return None;
        }
        if rate < 0.0 {
            inward.add(-rate);
        } else {
            outward.add(rate);
        }
        net.add(rate);
    }
    Some(PatchMassBalance {
        inward: inward.finite_total()?,
        outward: outward.finite_total()?,
        net_outward: net.finite_total()?,
    })
}

pub fn sum_nodal_forces(forces: impl IntoIterator<Item = [f64; 3]>) -> Option<[f64; 3]> {
    let mut forces = forces.into_iter().peekable();
    forces.peek()?;
    let mut sums = [CompensatedSum::default(); 3];
    for force in forces {
        for (sum, component) in sums.iter_mut().zip(force) {
            sum.add(component);
        }
    }
    let [x, y, z] = sums;
    Some([x.finite_total()?, y.finite_total()?, z.finite_total()?])
}

#[derive(Clone, Copy, Default)]
struct CompensatedSum {
    sum: f64,
    correction: f64,
}

impl CompensatedSum {
    fn add(&mut self, value: f64) {
        let next = self.sum + value;
        self.correction += if self.sum.abs() >= value.abs() {
            (self.sum - next) + value
        } else {
            (value - next) + self.sum
        };
        self.sum = next;
    }

    fn finite_total(self) -> Option<f64> {
        let total = self.sum + self.correction;
        total.is_finite().then_some(total)
    }
}
