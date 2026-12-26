use super::MaterialError;
use crate::{
    general::HyperelasticLaw,
    solid_analysis::material_cards::{
        check_hyperelastic_drucker_stability, hyperelastic_biaxial_true_stress,
        hyperelastic_planar_shear_true_stress, hyperelastic_uniaxial_true_stress,
    },
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TestMode {
    Tension,
    Biaxial,
    Shear,
    Creep,
    Cyclic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CurveConvention {
    Engineering,
    True,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FitTargetLaw {
    NeoHooke,
    MooneyRivlin,
    Yeoh,
    Ogden1,
    ArrudaBoyce,
    NortonCreep,
    PlasticIsotropic,
    PlasticKinematic,
    PlasticCombined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutOfRangePolicy {
    Warn,
    Refuse,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TestPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TestDataset {
    pub mode: TestMode,
    pub target_law: FitTargetLaw,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convention: Option<CurveConvention>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub young_modulus_pa: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creep_stress_pa: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compressibility_d1_per_pa: Option<f64>,
    pub points: Vec<TestPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FitResult {
    pub mode: TestMode,
    pub target_law: FitTargetLaw,
    pub converted_from_engineering: bool,
    pub detection_note: String,
    pub constants: BTreeMap<String, f64>,
    pub rms_error: f64,
    pub relative_rms_error: f64,
    pub max_relative_error: f64,
    pub r_squared: f64,
    pub valid_range: [f64; 2],
    pub stability_ok: bool,
    pub stability_detail: String,
    pub measured_series: Vec<[f64; 2]>,
    pub fitted_series: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FitEvaluation {
    pub x: f64,
    pub y: f64,
    pub in_range: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

pub fn fit_test_data(dataset: &TestDataset) -> Result<FitResult, MaterialError> {
    if dataset.points.len() < 3 {
        return Err(MaterialError::Invalid(
            "at least 3 test points are required to fit a material law".into(),
        ));
    }
    if dataset
        .points
        .iter()
        .any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        return Err(MaterialError::Invalid(
            "test data contains non-finite values".into(),
        ));
    }

    let (converted, detection_note, pts) = prepare_points(dataset)?;
    let x_min = pts.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let x_max = pts.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    let valid_range = [x_min, x_max];

    match dataset.target_law {
        FitTargetLaw::NeoHooke
        | FitTargetLaw::MooneyRivlin
        | FitTargetLaw::Yeoh
        | FitTargetLaw::Ogden1
        | FitTargetLaw::ArrudaBoyce => {
            fit_hyperelastic(dataset, converted, detection_note, &pts, valid_range)
        }
        FitTargetLaw::NortonCreep => fit_creep(dataset, &pts, valid_range),
        FitTargetLaw::PlasticIsotropic
        | FitTargetLaw::PlasticKinematic
        | FitTargetLaw::PlasticCombined => {
            fit_plastic(dataset, converted, detection_note, &pts, valid_range)
        }
    }
}

pub fn evaluate_fit_at(
    fit: &FitResult,
    x: f64,
    policy: OutOfRangePolicy,
) -> Result<FitEvaluation, MaterialError> {
    if !fit.stability_ok {
        return Err(MaterialError::Invalid(fit.stability_detail.clone()));
    }
    if !x.is_finite() {
        return Err(MaterialError::Invalid(
            "query value x must be finite".into(),
        ));
    }
    let [lo, hi] = fit.valid_range;
    let in_range = x >= lo && x <= hi;
    if !in_range && policy == OutOfRangePolicy::Refuse {
        return Err(MaterialError::Invalid(format!(
            "query value {x:.6} is outside measured fit range [{lo:.6}, {hi:.6}]"
        )));
    }
    let y = eval_fitted_law(fit, x);
    let warning = (!in_range).then(|| {
        format!(
            "query value {x:.6} lies outside measured range [{lo:.6}, {hi:.6}]; extrapolated prediction is unverified"
        )
    });
    Ok(FitEvaluation {
        x,
        y,
        in_range,
        warning,
    })
}

fn prepare_points(dataset: &TestDataset) -> Result<(bool, String, Vec<[f64; 2]>), MaterialError> {
    if matches!(dataset.mode, TestMode::Creep) {
        let pts = dataset.points.iter().map(|p| [p.x, p.y]).collect();
        return Ok((false, "Creep strain-time data used directly.".into(), pts));
    }
    let looks_engineering = detect_engineering_curve(&dataset.points, dataset.mode);
    let convert = match dataset.convention {
        Some(CurveConvention::Engineering) => true,
        Some(CurveConvention::True) => false,
        None => looks_engineering,
    };
    let note = match (dataset.convention, convert) {
        (Some(CurveConvention::Engineering), true) => {
            "Converted engineering stress-strain data to true stress and logarithmic strain.".into()
        }
        (Some(CurveConvention::True), false) => "True stress-strain convention stated by input.".into(),
        (None, true) => {
            "Detected engineering stress-strain curve (necking peak or nominal drop); converted to true stress and logarithmic strain.".into()
        }
        (None, false) => "No engineering necking peak detected; treated as true stress-strain.".into(),
        _ => String::new(),
    };
    if !convert {
        return Ok((
            false,
            note,
            dataset.points.iter().map(|p| [p.x, p.y]).collect(),
        ));
    }
    let mut out = Vec::with_capacity(dataset.points.len());
    for p in &dataset.points {
        if p.x <= -1.0 {
            return Err(MaterialError::Invalid(
                "engineering strain must be greater than -1".into(),
            ));
        }
        let eps_true = p.x.ln_1p();
        let sig_true = p.y * (1. + p.x);
        out.push([eps_true, sig_true]);
    }
    Ok((true, note, out))
}

fn detect_engineering_curve(points: &[TestPoint], mode: TestMode) -> bool {
    if !matches!(mode, TestMode::Tension | TestMode::Cyclic) || points.len() < 4 {
        return false;
    }
    let mut peak_idx = 0usize;
    let mut peak_val = f64::NEG_INFINITY;
    for (i, p) in points.iter().enumerate() {
        if p.x > 0. && p.y > peak_val {
            peak_val = p.y;
            peak_idx = i;
        }
    }
    if peak_idx > 0 && peak_idx + 1 < points.len() {
        let last = points[points.len() - 1];
        if last.x > points[peak_idx].x && last.y < 0.995 * peak_val && last.y > 0. {
            return true;
        }
    }
    false
}

fn stretch_from_true_strain(eps: f64) -> f64 {
    eps.exp()
}

fn hyper_basis_stress(mode: TestMode, law: &HyperelasticLaw, lambda: f64) -> f64 {
    match mode {
        TestMode::Biaxial => hyperelastic_biaxial_true_stress(law, lambda),
        TestMode::Shear => hyperelastic_planar_shear_true_stress(law, lambda),
        _ => hyperelastic_uniaxial_true_stress(law, lambda),
    }
}

fn fit_hyperelastic(
    dataset: &TestDataset,
    converted: bool,
    detection_note: String,
    pts: &[[f64; 2]],
    valid_range: [f64; 2],
) -> Result<FitResult, MaterialError> {
    let d1 = dataset.compressibility_d1_per_pa.unwrap_or(2.0e-8);
    let lambdas: Vec<f64> = pts.iter().map(|p| stretch_from_true_strain(p[0])).collect();
    let ys: Vec<f64> = pts.iter().map(|p| p[1]).collect();

    let (law, constants) = match dataset.target_law {
        FitTargetLaw::NeoHooke => {
            let unit = HyperelasticLaw::NeoHooke {
                c10_pa: 1.,
                d1_per_pa: d1,
            };
            let phi: Vec<f64> = lambdas
                .iter()
                .map(|&l| hyper_basis_stress(dataset.mode, &unit, l))
                .collect();
            let c10 = fit_1d_linear(&phi, &ys);
            if !c10.is_finite() || c10 <= 0. {
                return Err(MaterialError::Invalid(
                    "Neo-Hookean shear modulus must be positive and finite.".into(),
                ));
            }
            let law = HyperelasticLaw::NeoHooke {
                c10_pa: c10,
                d1_per_pa: d1,
            };
            let mut c = BTreeMap::new();
            c.insert("c10_pa".into(), c10);
            c.insert("d1_per_pa".into(), d1);
            (law, c)
        }
        FitTargetLaw::MooneyRivlin => {
            let u1 = HyperelasticLaw::MooneyRivlin {
                c10_pa: 1.,
                c01_pa: 0.,
                d1_per_pa: d1,
            };
            let u2 = HyperelasticLaw::MooneyRivlin {
                c10_pa: 0.,
                c01_pa: 1.,
                d1_per_pa: d1,
            };
            let phi1: Vec<f64> = lambdas
                .iter()
                .map(|&l| hyper_basis_stress(dataset.mode, &u1, l))
                .collect();
            let phi2: Vec<f64> = lambdas
                .iter()
                .map(|&l| hyper_basis_stress(dataset.mode, &u2, l))
                .collect();
            let [c10, c01] = solve_2x2_ls(&phi1, &phi2, &ys)?;
            let law = HyperelasticLaw::MooneyRivlin {
                c10_pa: c10,
                c01_pa: c01,
                d1_per_pa: d1,
            };
            let mut c = BTreeMap::new();
            c.insert("c10_pa".into(), c10);
            c.insert("c01_pa".into(), c01);
            c.insert("d1_per_pa".into(), d1);
            (law, c)
        }
        FitTargetLaw::Yeoh => {
            let u1 = HyperelasticLaw::Yeoh {
                c10_pa: 1.,
                c20_pa: 0.,
                c30_pa: 0.,
                d1_per_pa: d1,
                d2_per_pa: 0.,
                d3_per_pa: 0.,
            };
            let u2 = HyperelasticLaw::Yeoh {
                c10_pa: 0.,
                c20_pa: 1.,
                c30_pa: 0.,
                d1_per_pa: d1,
                d2_per_pa: 0.,
                d3_per_pa: 0.,
            };
            let u3 = HyperelasticLaw::Yeoh {
                c10_pa: 0.,
                c20_pa: 0.,
                c30_pa: 1.,
                d1_per_pa: d1,
                d2_per_pa: 0.,
                d3_per_pa: 0.,
            };
            let p1: Vec<f64> = lambdas
                .iter()
                .map(|&l| hyper_basis_stress(dataset.mode, &u1, l))
                .collect();
            let p2: Vec<f64> = lambdas
                .iter()
                .map(|&l| hyper_basis_stress(dataset.mode, &u2, l))
                .collect();
            let p3: Vec<f64> = lambdas
                .iter()
                .map(|&l| hyper_basis_stress(dataset.mode, &u3, l))
                .collect();
            let [c10, c20, c30] = solve_3x3_ls(&p1, &p2, &p3, &ys)?;
            let law = HyperelasticLaw::Yeoh {
                c10_pa: c10,
                c20_pa: c20,
                c30_pa: c30,
                d1_per_pa: d1,
                d2_per_pa: 0.,
                d3_per_pa: 0.,
            };
            let mut c = BTreeMap::new();
            c.insert("c10_pa".into(), c10);
            c.insert("c20_pa".into(), c20);
            c.insert("c30_pa".into(), c30);
            c.insert("d1_per_pa".into(), d1);
            (law, c)
        }
        FitTargetLaw::Ogden1 => {
            let mut best: Option<(f64, f64, f64)> = None;
            for step in -40..=80 {
                let alpha = step as f64 * 0.25;
                if alpha.abs() < 0.1 {
                    continue;
                }
                let unit = HyperelasticLaw::Ogden {
                    terms: vec![crate::general::OgdenTerm {
                        mu_pa: 1.,
                        alpha,
                        d_per_pa: d1,
                    }],
                };
                let phi: Vec<f64> = lambdas
                    .iter()
                    .map(|&l| hyper_basis_stress(dataset.mode, &unit, l))
                    .collect();
                let mu = fit_1d_linear(&phi, &ys);
                if !mu.is_finite() || mu <= 0. {
                    continue;
                }
                let err: f64 = phi.iter().zip(&ys).map(|(p, y)| (mu * p - y).powi(2)).sum();
                if err.is_finite() && best.is_none_or(|(best_err, _, _)| err < best_err) {
                    best = Some((err, mu, alpha));
                }
            }
            let Some((_, mu, alpha)) = best else {
                return Err(MaterialError::Invalid(
                    "Ogden shear modulus must be positive and finite.".into(),
                ));
            };
            let law = HyperelasticLaw::Ogden {
                terms: vec![crate::general::OgdenTerm {
                    mu_pa: mu,
                    alpha,
                    d_per_pa: d1,
                }],
            };
            let mut c = BTreeMap::new();
            c.insert("mu_1_pa".into(), mu);
            c.insert("alpha_1".into(), alpha);
            c.insert("d1_per_pa".into(), d1);
            (law, c)
        }
        FitTargetLaw::ArrudaBoyce => {
            let mut best: Option<(f64, f64, f64)> = None;
            for step in 15..=250 {
                let lm = step as f64 * 0.1;
                let unit = HyperelasticLaw::ArrudaBoyce {
                    mu_pa: 1.,
                    lambda_m: lm,
                    d_per_pa: d1,
                };
                let phi: Vec<f64> = lambdas
                    .iter()
                    .map(|&l| hyper_basis_stress(dataset.mode, &unit, l))
                    .collect();
                let mu = fit_1d_linear(&phi, &ys);
                if !mu.is_finite() || mu <= 0. {
                    continue;
                }
                let err: f64 = phi.iter().zip(&ys).map(|(p, y)| (mu * p - y).powi(2)).sum();
                if err.is_finite() && best.is_none_or(|(best_err, _, _)| err < best_err) {
                    best = Some((err, mu, lm));
                }
            }
            let Some((_, mu, lm)) = best else {
                return Err(MaterialError::Invalid(
                    "Arruda-Boyce shear modulus must be positive and finite.".into(),
                ));
            };
            let law = HyperelasticLaw::ArrudaBoyce {
                mu_pa: mu,
                lambda_m: lm,
                d_per_pa: d1,
            };
            let mut c = BTreeMap::new();
            c.insert("mu_pa".into(), mu);
            c.insert("lambda_m".into(), lm);
            c.insert("d_per_pa".into(), d1);
            (law, c)
        }
        _ => unreachable!(),
    };

    let preds: Vec<f64> = lambdas
        .iter()
        .map(|&l| hyper_basis_stress(dataset.mode, &law, l))
        .collect();
    let (rms_error, relative_rms_error, max_relative_error, r_squared) = error_metrics(&ys, &preds);
    let stretch_lo = valid_range[0].exp().min(0.6);
    let stretch_hi = valid_range[1].exp().max(2.0);
    let (stability_ok, stability_detail) =
        check_hyperelastic_drucker_stability(&law, [stretch_lo, stretch_hi]);
    let fitted_series = sample_curve(valid_range, 41, |x| {
        hyper_basis_stress(dataset.mode, &law, x.exp())
    });
    if !stability_ok {
        return Err(MaterialError::Invalid(stability_detail));
    }
    let warnings = Vec::new();
    Ok(FitResult {
        mode: dataset.mode,
        target_law: dataset.target_law,
        converted_from_engineering: converted,
        detection_note,
        constants,
        rms_error,
        relative_rms_error,
        max_relative_error,
        r_squared,
        valid_range,
        stability_ok,
        stability_detail,
        measured_series: pts.to_vec(),
        fitted_series,
        warnings,
    })
}

fn fit_creep(
    dataset: &TestDataset,
    pts: &[[f64; 2]],
    valid_range: [f64; 2],
) -> Result<FitResult, MaterialError> {
    let stress = dataset
        .creep_stress_pa
        .ok_or_else(|| MaterialError::Invalid("Specify the applied creep stress in Pa.".into()))?;
    if !stress.is_finite() || stress <= 0. {
        return Err(MaterialError::Invalid(
            "creep_stress_pa must be positive".into(),
        ));
    }
    let pos: Vec<[f64; 2]> = pts
        .iter()
        .copied()
        .filter(|p| p[0] > 0. && p[1] > 0.)
        .collect();
    if pts
        .iter()
        .any(|&[time, strain]| time < 0. || strain < 0. || (time == 0.) != (strain == 0.))
    {
        return Err(MaterialError::Invalid(
            "Use positive creep times and strains, with an optional zero origin.".into(),
        ));
    }
    if pos.len() < 2 {
        return Err(MaterialError::Invalid(
            "creep fit needs at least two positive (time, creep_strain) points".into(),
        ));
    }
    let lx: Vec<f64> = pos.iter().map(|p| p[0].ln()).collect();
    let ly: Vec<f64> = pos.iter().map(|p| p[1].ln()).collect();
    let n_pts = pos.len() as f64;
    let mx = lx.iter().sum::<f64>() / n_pts;
    let my = ly.iter().sum::<f64>() / n_pts;
    let num: f64 = lx.iter().zip(&ly).map(|(x, y)| (x - mx) * (y - my)).sum();
    let den: f64 = lx.iter().map(|x| (x - mx).powi(2)).sum();
    if den <= 1e-18 {
        return Err(MaterialError::Invalid(
            "creep fitting requires distinct positive times".into(),
        ));
    }
    let slope = num / den;
    if !slope.is_finite() || slope <= 0. || slope > 1. + 1e-12 {
        return Err(MaterialError::Invalid(
            "The fitted Norton time exponent must be greater than -1 and at most zero.".into(),
        ));
    }
    let slope = slope.min(1.);
    let intercept = my - slope * mx;
    let m = slope - 1.;
    let k_time = intercept.exp();
    let n_exp = 3.0;
    let coeff_a = k_time * (m + 1.0) / stress.powf(n_exp);

    let eval = |t: f64| {
        if t <= 0. {
            0.
        } else {
            coeff_a * stress.powf(n_exp) * t.powf(m + 1.0) / (m + 1.0)
        }
    };
    let ys: Vec<f64> = pts.iter().map(|p| p[1]).collect();
    let preds: Vec<f64> = pts.iter().map(|p| eval(p[0])).collect();
    let (rms_error, relative_rms_error, max_relative_error, r_squared) = error_metrics(&ys, &preds);
    let stability_ok = coeff_a > 0. && m > -1.0 && m <= 0.0;
    let stability_detail: String = if stability_ok {
        "Norton-Bailey creep parameters are positive with admissible time exponent (-1 < m <= 0)."
            .into()
    } else {
        "Fitted creep parameters fall outside admissible Norton-Bailey bounds.".into()
    };
    let mut constants = BTreeMap::new();
    constants.insert("coefficient_a".into(), coeff_a);
    constants.insert("stress_exponent_n".into(), n_exp);
    constants.insert("time_exponent_m".into(), m);
    constants.insert("reference_stress_pa".into(), stress);
    let fitted_series = sample_curve(valid_range, 41, eval);
    Ok(FitResult {
        mode: dataset.mode,
        target_law: dataset.target_law,
        converted_from_engineering: false,
        detection_note: "Creep strain-time data fitted to Norton-Bailey law.".into(),
        constants,
        rms_error,
        relative_rms_error,
        max_relative_error,
        r_squared,
        valid_range,
        stability_ok,
        stability_detail,
        measured_series: pts.to_vec(),
        fitted_series,
        warnings: vec!["A single stress level fixes only the time dependence. The stress exponent is assumed to be 3.".into()],
    })
}

fn fit_plastic(
    dataset: &TestDataset,
    converted: bool,
    detection_note: String,
    pts: &[[f64; 2]],
    valid_range: [f64; 2],
) -> Result<FitResult, MaterialError> {
    let e_mod = dataset.young_modulus_pa.unwrap_or(2.0e11);
    if !e_mod.is_finite() || e_mod <= 0. {
        return Err(MaterialError::Invalid(
            "Young modulus must be finite and positive".into(),
        ));
    }
    let plastic_pts: Vec<[f64; 2]> = pts
        .iter()
        .filter_map(|&[eps, sig]| {
            let ep = eps - sig / e_mod;
            (ep >= -1e-6 && sig > 0.).then_some([ep.max(0.), sig])
        })
        .collect();
    if plastic_pts.len() < 2 {
        return Err(MaterialError::Invalid(
            "Provide at least two tensile points beyond yield.".into(),
        ));
    }
    let xs: Vec<f64> = plastic_pts.iter().map(|p| p[0]).collect();
    let ys: Vec<f64> = plastic_pts.iter().map(|p| p[1]).collect();
    let n = xs.len() as f64;
    let mx = xs.iter().sum::<f64>() / n;
    let my = ys.iter().sum::<f64>() / n;
    let num: f64 = xs.iter().zip(&ys).map(|(x, y)| (x - mx) * (y - my)).sum();
    let den: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
    if den <= 1e-18 {
        return Err(MaterialError::Invalid(
            "Hardening requires distinct plastic strains.".into(),
        ));
    }
    let h_mod = num / den;
    let sigma_y0 = my - h_mod * mx;
    if !sigma_y0.is_finite() || !h_mod.is_finite() || sigma_y0 <= 0. || h_mod < 0. {
        return Err(MaterialError::Invalid(
            "The tensile fit requires positive yield stress and non-negative hardening.".into(),
        ));
    }
    let stability_ok = h_mod >= 0. && sigma_y0 > 0.;
    let stability_detail: String = if stability_ok {
        "Hardening slope is non-negative (Drucker-stable plasticity without softening).".into()
    } else {
        "Negative hardening modulus detected (softening); refused for standard plasticity.".into()
    };
    let eval = |ep: f64| sigma_y0 + h_mod * ep.max(0.);
    let preds: Vec<f64> = xs.iter().map(|&x| eval(x)).collect();
    let (rms_error, relative_rms_error, max_relative_error, r_squared) = error_metrics(&ys, &preds);
    let p_min = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let p_max = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let p_range = if p_max > p_min {
        [p_min, p_max]
    } else {
        valid_range
    };
    let mut constants = BTreeMap::new();
    constants.insert("yield_stress_pa".into(), sigma_y0);
    constants.insert("hardening_modulus_pa".into(), h_mod);
    if dataset.target_law == FitTargetLaw::PlasticCombined {
        constants.insert("isotropic_share".into(), 0.5);
        constants.insert("kinematic_share".into(), 0.5);
    }
    let fitted_series = sample_curve(p_range, 41, eval);
    let mut warnings = Vec::new();
    if !stability_ok {
        warnings.push(stability_detail.clone());
    }
    if dataset.target_law == FitTargetLaw::PlasticCombined {
        warnings.push("The tensile envelope assumes equal isotropic and kinematic shares. Reverse yielding requires separate calibration.".into());
    }
    Ok(FitResult {
        mode: dataset.mode,
        target_law: dataset.target_law,
        converted_from_engineering: converted,
        detection_note,
        constants,
        rms_error,
        relative_rms_error,
        max_relative_error,
        r_squared,
        valid_range: p_range,
        stability_ok,
        stability_detail,
        measured_series: plastic_pts,
        fitted_series,
        warnings,
    })
}

fn eval_fitted_law(fit: &FitResult, x: f64) -> f64 {
    let get = |k: &str| fit.constants.get(k).copied().unwrap_or(0.);
    match fit.target_law {
        FitTargetLaw::NeoHooke => {
            let law = HyperelasticLaw::NeoHooke {
                c10_pa: get("c10_pa"),
                d1_per_pa: get("d1_per_pa"),
            };
            hyper_basis_stress(fit.mode, &law, x.exp())
        }
        FitTargetLaw::MooneyRivlin => {
            let law = HyperelasticLaw::MooneyRivlin {
                c10_pa: get("c10_pa"),
                c01_pa: get("c01_pa"),
                d1_per_pa: get("d1_per_pa"),
            };
            hyper_basis_stress(fit.mode, &law, x.exp())
        }
        FitTargetLaw::Yeoh => {
            let law = HyperelasticLaw::Yeoh {
                c10_pa: get("c10_pa"),
                c20_pa: get("c20_pa"),
                c30_pa: get("c30_pa"),
                d1_per_pa: get("d1_per_pa"),
                d2_per_pa: 0.,
                d3_per_pa: 0.,
            };
            hyper_basis_stress(fit.mode, &law, x.exp())
        }
        FitTargetLaw::Ogden1 => {
            let law = HyperelasticLaw::Ogden {
                terms: vec![crate::general::OgdenTerm {
                    mu_pa: get("mu_1_pa"),
                    alpha: get("alpha_1"),
                    d_per_pa: get("d1_per_pa"),
                }],
            };
            hyper_basis_stress(fit.mode, &law, x.exp())
        }
        FitTargetLaw::ArrudaBoyce => {
            let law = HyperelasticLaw::ArrudaBoyce {
                mu_pa: get("mu_pa"),
                lambda_m: get("lambda_m"),
                d_per_pa: get("d_per_pa"),
            };
            hyper_basis_stress(fit.mode, &law, x.exp())
        }
        FitTargetLaw::NortonCreep => {
            let a = get("coefficient_a");
            let n = get("stress_exponent_n");
            let m = get("time_exponent_m");
            let s = get("reference_stress_pa");
            if x <= 0. {
                0.
            } else {
                a * s.powf(n) * x.powf(m + 1.) / (m + 1.)
            }
        }
        FitTargetLaw::PlasticIsotropic
        | FitTargetLaw::PlasticKinematic
        | FitTargetLaw::PlasticCombined => {
            get("yield_stress_pa") + get("hardening_modulus_pa") * x.max(0.)
        }
    }
}

fn fit_1d_linear(phi: &[f64], y: &[f64]) -> f64 {
    let num: f64 = phi.iter().zip(y).map(|(p, v)| p * v).sum();
    let den: f64 = phi.iter().map(|p| p * p).sum();
    if den > 1e-30 { num / den } else { 0. }
}

fn solve_2x2_ls(p1: &[f64], p2: &[f64], y: &[f64]) -> Result<[f64; 2], MaterialError> {
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let a11 = dot(p1, p1);
    let a12 = dot(p1, p2);
    let a22 = dot(p2, p2);
    let b1 = dot(p1, y);
    let b2 = dot(p2, y);
    let det = a11 * a22 - a12 * a12;
    if det.abs() < 1e-30 {
        return Err(MaterialError::Invalid(
            "test data is rank-deficient for two-parameter fit".into(),
        ));
    }
    Ok([(a22 * b1 - a12 * b2) / det, (-a12 * b1 + a11 * b2) / det])
}

fn solve_3x3_ls(p1: &[f64], p2: &[f64], p3: &[f64], y: &[f64]) -> Result<[f64; 3], MaterialError> {
    let cols = [p1, p2, p3];
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let mut a = [[0.; 4]; 3];
    for i in 0..3 {
        for j in 0..3 {
            a[i][j] = dot(cols[i], cols[j]);
        }
        a[i][3] = dot(cols[i], y);
    }
    for i in 0..3 {
        let mut pivot = i;
        for r in (i + 1)..3 {
            if a[r][i].abs() > a[pivot][i].abs() {
                pivot = r;
            }
        }
        if a[pivot][i].abs() < 1e-30 {
            return Err(MaterialError::Invalid(
                "test data is rank-deficient for three-parameter fit".into(),
            ));
        }
        a.swap(i, pivot);
        let div = a[i][i];
        for item in &mut a[i][i..4] {
            *item /= div;
        }
        let pivot_row = a[i];
        for (r, row) in a.iter_mut().enumerate() {
            if r != i {
                let factor = row[i];
                for (entry, pivot) in row[i..].iter_mut().zip(&pivot_row[i..]) {
                    *entry -= factor * pivot;
                }
            }
        }
    }
    Ok([a[0][3], a[1][3], a[2][3]])
}

fn error_metrics(y: &[f64], pred: &[f64]) -> (f64, f64, f64, f64) {
    let n = y.len().max(1) as f64;
    let ss_res: f64 = y.iter().zip(pred).map(|(a, b)| (a - b).powi(2)).sum();
    let rms = (ss_res / n).sqrt();
    let scale = y.iter().map(|v| v.abs()).fold(0., f64::max).max(1e-12);
    let rel_rms = rms / scale;
    let max_rel = y
        .iter()
        .zip(pred)
        .map(|(a, b)| (a - b).abs() / a.abs().max(0.05 * scale))
        .fold(0., f64::max);
    let mean = y.iter().sum::<f64>() / n;
    let ss_tot: f64 = y.iter().map(|a| (a - mean).powi(2)).sum();
    let r2 = if ss_tot > 1e-30 {
        1. - ss_res / ss_tot
    } else {
        1.
    };
    (rms, rel_rms, max_rel, r2)
}

fn sample_curve(range: [f64; 2], count: usize, f: impl Fn(f64) -> f64) -> Vec<[f64; 2]> {
    let n = count.max(2);
    (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            let x = range[0] + t * (range[1] - range[0]);
            [x, f(x)]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creep_requires_known_stress_and_an_admissible_time_exponent() {
        let mut data = TestDataset {
            mode: TestMode::Creep,
            target_law: FitTargetLaw::NortonCreep,
            convention: None,
            young_modulus_pa: None,
            creep_stress_pa: None,
            compressibility_d1_per_pa: None,
            points: [1., 4., 9.]
                .into_iter()
                .map(|t: f64| TestPoint {
                    x: t,
                    y: 2e-5 * t.sqrt(),
                })
                .collect(),
        };
        assert!(fit_test_data(&data).is_err());
        data.creep_stress_pa = Some(1e8);
        let fit = fit_test_data(&data).unwrap();
        assert!(fit.relative_rms_error < 1e-12);
        for point in &mut data.points {
            point.y = point.x.powi(2);
        }
        assert!(fit_test_data(&data).is_err());
    }

    #[test]
    fn noisy_tension_keeps_a_measured_range_and_rejects_softening() {
        let mut data = TestDataset {
            mode: TestMode::Tension,
            target_law: FitTargetLaw::NeoHooke,
            convention: Some(CurveConvention::True),
            young_modulus_pa: None,
            creep_stress_pa: None,
            compressibility_d1_per_pa: Some(2e-8),
            points: Vec::new(),
        };
        for i in 1..=8 {
            let stretch = 1. + f64::from(i) / 20.;
            let noise = if i % 2 == 0 { 500. } else { -500. };
            data.points.push(TestPoint {
                x: stretch.ln(),
                y: 1e6 * (stretch * stretch - 1. / stretch) + noise,
            });
        }
        let fit = fit_test_data(&data).unwrap();
        assert!(fit.rms_error > 0. && fit.rms_error <= 501.);
        assert!(evaluate_fit_at(&fit, fit.valid_range[1], OutOfRangePolicy::Refuse).is_ok());
        assert!(
            evaluate_fit_at(&fit, fit.valid_range[0] - 0.01, OutOfRangePolicy::Refuse).is_err()
        );
        for point in &mut data.points {
            point.y = -point.y;
        }
        assert!(fit_test_data(&data).is_err());
        data.points.truncate(2);
        assert!(fit_test_data(&data).is_err());
    }

    #[test]
    fn fits_mooney_rivlin_and_checks_out_of_range() {
        let true_law = HyperelasticLaw::MooneyRivlin {
            c10_pa: 4.0e5,
            c01_pa: 1.0e5,
            d1_per_pa: 2.0e-8,
        };
        let points: Vec<TestPoint> = (1..=8)
            .map(|i| {
                let lam = 1.0 + 0.05 * i as f64;
                TestPoint {
                    x: lam.ln(),
                    y: hyperelastic_uniaxial_true_stress(&true_law, lam),
                }
            })
            .collect();
        let fit = fit_test_data(&TestDataset {
            mode: TestMode::Tension,
            target_law: FitTargetLaw::MooneyRivlin,
            convention: Some(CurveConvention::True),
            young_modulus_pa: None,
            creep_stress_pa: None,
            compressibility_d1_per_pa: Some(2.0e-8),
            points,
        })
        .unwrap();
        assert!((fit.constants["c10_pa"] - 4.0e5).abs() < 1.0);
        assert!((fit.constants["c01_pa"] - 1.0e5).abs() < 1.0);
        assert!(fit.relative_rms_error < 1e-9);
        assert!(fit.stability_ok);
        assert_eq!(fit.fitted_series.len(), 41);

        let warned = evaluate_fit_at(&fit, 1.0, OutOfRangePolicy::Warn).unwrap();
        assert!(!warned.in_range);
        assert!(warned.warning.is_some());
        assert!(evaluate_fit_at(&fit, 1.0, OutOfRangePolicy::Refuse).is_err());
    }

    #[test]
    fn detects_and_converts_engineering_tension_curve() {
        let points = vec![
            TestPoint { x: 0.002, y: 250e6 },
            TestPoint { x: 0.05, y: 310e6 },
            TestPoint { x: 0.12, y: 340e6 },
            TestPoint { x: 0.20, y: 325e6 },
        ];
        let fit = fit_test_data(&TestDataset {
            mode: TestMode::Tension,
            target_law: FitTargetLaw::PlasticIsotropic,
            convention: None,
            young_modulus_pa: Some(200e9),
            creep_stress_pa: None,
            compressibility_d1_per_pa: None,
            points,
        })
        .unwrap();
        assert!(fit.converted_from_engineering);
        assert!(fit.stability_ok);
        assert!(fit.constants["hardening_modulus_pa"] > 0.);
    }

    #[test]
    fn ogden_and_arruda_boyce_reject_inverted_stress_data() {
        let inverted: Vec<TestPoint> = (1..=6)
            .map(|i| {
                let lam = 1.0 + 0.1 * i as f64;
                TestPoint {
                    x: lam.ln(),
                    y: -1e5 * (lam * lam - 1.0 / lam),
                }
            })
            .collect();
        for target_law in [FitTargetLaw::Ogden1, FitTargetLaw::ArrudaBoyce] {
            let err = fit_test_data(&TestDataset {
                mode: TestMode::Tension,
                target_law,
                convention: Some(CurveConvention::True),
                young_modulus_pa: None,
                creep_stress_pa: None,
                compressibility_d1_per_pa: Some(2.0e-8),
                points: inverted.clone(),
            });
            assert!(err.is_err());
        }
    }
}
