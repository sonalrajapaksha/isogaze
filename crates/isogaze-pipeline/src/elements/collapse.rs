use crate::{SolveError, geometry::*};

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct PathPoint {
    pub shortening_m: f64,
    pub reaction_n: f64,
}

#[derive(Debug, serde::Serialize)]
pub struct Collapse {
    pub peak: PathPoint,
    pub bracket_n: [f64; 2],
}

pub fn imperfect_nodes(
    nodes: &[Vector],
    mode: &[Vector],
    amplitude_m: f64,
) -> Result<Vec<Vector>, SolveError> {
    let invalid = || {
        SolveError::InvalidCase("Select a finite non-rigid buckling shape on this mesh and specify its signed peak amplitude in metres.".into())
    };
    if nodes.len() != mode.len()
        || nodes.len() < 2
        || !amplitude_m.is_finite()
        || amplitude_m == 0.
        || nodes.iter().chain(mode).flatten().any(|x| !x.is_finite())
    {
        return Err(invalid());
    }
    let largest = mode.iter().copied().map(norm).fold(0., f64::max);
    if largest == 0. || !largest.is_finite() || mode.iter().all(|&v| v == mode[0]) {
        return Err(invalid());
    }
    nodes
        .iter()
        .zip(mode)
        .map(|(&p, &v)| {
            let shifted = add(p, scale(v, amplitude_m / largest));
            if shifted.iter().all(|x| x.is_finite()) {
                Ok(shifted)
            } else {
                Err(invalid())
            }
        })
        .collect()
}

pub fn collapse_peak(path: &[PathPoint]) -> Result<Collapse, SolveError> {
    if path.len() < 4
        || path.iter().any(|p| {
            !p.shortening_m.is_finite()
                || !p.reaction_n.is_finite()
                || p.shortening_m < 0.
                || p.reaction_n < 0.
        })
        || path
            .windows(2)
            .any(|p| p[1].shortening_m <= p[0].shortening_m)
        || path[0].reaction_n != 0.
    {
        return Err(SolveError::InvalidCase("Start with the unloaded shape and record increasing shortening and positive compressive reactions in newtons.".into()));
    }
    let index=path.windows(3).position(|p|p[1].reaction_n>p[0].reaction_n && p[2].reaction_n<p[1].reaction_n).ok_or_else(||SolveError::Unsupported("A linear eigenvalue alone cannot establish thin-shell collapse. Apply a measured imperfection and continue displacement control beyond the first load peak.".into()))?+1;
    let peak = path[index];
    let bracket_n = [path[index - 1].reaction_n, path[index + 1].reaction_n];
    Ok(Collapse { peak, bracket_n })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_sign_and_unbracketed_load() {
        let shape = imperfect_nodes(
            &[[0.; 3], [1., 0., 0.], [2., 0., 0.]],
            &[[0.; 3], [0., 2., 0.], [0.; 3]],
            -0.001,
        )
        .unwrap();
        assert_eq!(shape[1], [1., -0.001, 0.]);
        let path = [0., 10., 19., 20., 18., 22.].map(|r| PathPoint {
            shortening_m: 0.,
            reaction_n: r,
        });
        let mut history = path;
        for (i, step) in history.iter_mut().enumerate() {
            step.shortening_m = i as f64 * 0.0001
        }
        assert!(collapse_peak(&history[..4]).is_err());
        assert_eq!(collapse_peak(&history).unwrap().peak.reaction_n, 20.);
        assert!(collapse_peak(&path).is_err());
    }
}
