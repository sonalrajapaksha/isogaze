use crate::{CheckOutcome, ReportCheck, ReportError, Verdict, check_outcome, measurement};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

use super::dynamics::SpectralMoments;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeanStressModel {
    None,
    Goodman,
    Gerber,
    Swt,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SnMaterial {
    pub sn_coefficient_pa: f64,
    pub sn_exponent: f64,
    pub ultimate_strength_pa: f64,
    pub endurance_limit_pa: Option<f64>,
    pub scatter_log10_std: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnMaterial {
    pub young_modulus_pa: f64,
    pub fatigue_strength_coeff_pa: f64,
    pub fatigue_strength_exp: f64,
    pub fatigue_ductility_coeff: f64,
    pub fatigue_ductility_exp: f64,
    pub cyclic_strength_coeff_pa: f64,
    pub cyclic_hardening_exp: f64,
    pub scatter_log10_std: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RainflowCycle {
    pub range: f64,
    pub mean: f64,
    pub count: f64,
}

pub fn equivalent_stress_amplitude(
    sigma_a: f64,
    sigma_m: f64,
    ultimate_pa: f64,
    model: MeanStressModel,
) -> f64 {
    if sigma_a <= 0.0 {
        return 0.0;
    }
    match model {
        MeanStressModel::None => sigma_a,
        MeanStressModel::Goodman => {
            if sigma_m <= 0.0 {
                sigma_a
            } else if sigma_m >= ultimate_pa {
                f64::INFINITY
            } else {
                sigma_a / (1.0 - sigma_m / ultimate_pa)
            }
        }
        MeanStressModel::Gerber => {
            if sigma_m <= 0.0 {
                sigma_a
            } else if sigma_m >= ultimate_pa {
                f64::INFINITY
            } else {
                sigma_a / (1.0 - (sigma_m / ultimate_pa).powi(2))
            }
        }
        MeanStressModel::Swt => {
            let sigma_max = sigma_m + sigma_a;
            if sigma_max <= 0.0 {
                0.0
            } else {
                (sigma_max * sigma_a).sqrt()
            }
        }
    }
}

pub fn stress_life_cycles(
    sigma_a: f64,
    sigma_m: f64,
    material: &SnMaterial,
    model: MeanStressModel,
    marin_factor: f64,
) -> f64 {
    let k = marin_factor.clamp(0.05, 1.5);
    let sigma_eq =
        equivalent_stress_amplitude(sigma_a, sigma_m, material.ultimate_strength_pa, model) / k;
    if !sigma_eq.is_finite() {
        return 1.0;
    }
    if sigma_eq <= 0.0 {
        return f64::INFINITY;
    }
    if let Some(se) = material.endurance_limit_pa
        && sigma_eq <= se
    {
        return f64::INFINITY;
    }
    let ratio = sigma_eq / material.sn_coefficient_pa;
    let two_n = ratio.powf(1.0 / material.sn_exponent);
    (0.5 * two_n).max(1.0)
}

pub fn neuber_local_stress_strain(
    nominal_stress_a: f64,
    kt: f64,
    e: f64,
    k_prime: f64,
    n_prime: f64,
) -> (f64, f64) {
    let s_nom = (kt * nominal_stress_a).abs();
    if s_nom <= 0.0 {
        return (0.0, 0.0);
    }
    let rhs = s_nom * s_nom / e;
    let mut sigma = s_nom.min(k_prime);
    for _ in 0..80 {
        let eps_el = sigma / e;
        let eps_pl = (sigma / k_prime).powf(1.0 / n_prime);
        let f = sigma * (eps_el + eps_pl) - rhs;
        if f.abs() <= 1e-12 * rhs.max(1e-12) {
            break;
        }
        let df = 2.0 * eps_el + (1.0 + 1.0 / n_prime) * eps_pl;
        let next = (sigma - f / df).max(1e-6);
        sigma = next;
    }
    let eps = sigma / e + (sigma / k_prime).powf(1.0 / n_prime);
    (sigma, eps)
}

pub fn strain_life_cycles(
    nominal_stress_a: f64,
    sigma_m: f64,
    kt: f64,
    material: &EnMaterial,
    model: MeanStressModel,
    marin_factor: f64,
) -> f64 {
    let k = marin_factor.clamp(0.05, 1.5);
    let (sigma_a, eps_a) = neuber_local_stress_strain(
        nominal_stress_a / k,
        kt,
        material.young_modulus_pa,
        material.cyclic_strength_coeff_pa,
        material.cyclic_hardening_exp,
    );
    if eps_a <= 0.0 {
        return f64::INFINITY;
    }
    let sf = material.fatigue_strength_coeff_pa;
    let e = material.young_modulus_pa;
    let b = material.fatigue_strength_exp;
    let ef = material.fatigue_ductility_coeff;
    let c = material.fatigue_ductility_exp;
    let (target, c1, p1, c2, p2) = match model {
        MeanStressModel::None => (eps_a, sf / e, b, ef, c),
        MeanStressModel::Goodman | MeanStressModel::Gerber => {
            let eff_sf = (sf - sigma_m.max(0.0)).max(1.0);
            (eps_a, eff_sf / e, b, ef, c)
        }
        MeanStressModel::Swt => {
            let sigma_max = sigma_a + sigma_m;
            if sigma_max <= 0.0 {
                return f64::INFINITY;
            }
            (sigma_max * eps_a, sf * sf / e, 2.0 * b, sf * ef, b + c)
        }
    };
    let eval = |log_two_n: f64| -> f64 {
        let two_n = 10.0_f64.powf(log_two_n);
        c1 * two_n.powf(p1) + c2 * two_n.powf(p2)
    };
    let mut lo = 0.0_f64;
    let mut hi = 12.0_f64;
    if eval(lo) <= target {
        return 1.0;
    }
    if eval(hi) >= target {
        return 0.5 * 10.0_f64.powf(hi);
    }
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if eval(mid) > target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * 10.0_f64.powf(0.5 * (lo + hi))
}

pub fn rainflow_count(history: &[f64]) -> Vec<RainflowCycle> {
    let mut turning = Vec::new();
    for &x in history {
        if turning.last().is_some_and(|&prev| prev == x) {
            continue;
        }
        while turning.len() >= 2 {
            let n = turning.len();
            let d1 = turning[n - 1] - turning[n - 2];
            let d2 = x - turning[n - 1];
            if d1 * d2 >= 0.0 {
                turning.pop();
            } else {
                break;
            }
        }
        turning.push(x);
    }
    let mut stack: Vec<f64> = Vec::new();
    let mut cycles = Vec::new();
    for x in turning {
        stack.push(x);
        while stack.len() >= 4 {
            let n = stack.len();
            let r1 = (stack[n - 3] - stack[n - 4]).abs();
            let r2 = (stack[n - 2] - stack[n - 3]).abs();
            let r3 = (stack[n - 1] - stack[n - 2]).abs();
            if r2 <= r1 && r2 <= r3 {
                let mean = 0.5 * (stack[n - 2] + stack[n - 3]);
                cycles.push(RainflowCycle {
                    range: r2,
                    mean,
                    count: 1.0,
                });
                let last = stack.pop().unwrap();
                stack.pop();
                stack.pop();
                stack.push(last);
            } else {
                break;
            }
        }
    }
    for pair in stack.windows(2) {
        cycles.push(RainflowCycle {
            range: (pair[1] - pair[0]).abs(),
            mean: 0.5 * (pair[0] + pair[1]),
            count: 0.5,
        });
    }
    cycles
}

pub fn miner_damage_sum(cycles: &[RainflowCycle], life_of: impl Fn(f64, f64) -> f64) -> f64 {
    cycles
        .iter()
        .map(|cycle| {
            let n = life_of(0.5 * cycle.range, cycle.mean);
            if n.is_infinite() {
                0.0
            } else {
                cycle.count / n.max(1e-30)
            }
        })
        .sum()
}

pub fn critical_plane_findley(
    stress_max: [f64; 6],
    stress_min: [f64; 6],
    findley_k: f64,
) -> (f64, [f64; 3]) {
    let traction = |s: [f64; 6], n: [f64; 3]| -> [f64; 3] {
        [
            s[0] * n[0] + s[3] * n[1] + s[5] * n[2],
            s[3] * n[0] + s[1] * n[1] + s[4] * n[2],
            s[5] * n[0] + s[4] * n[1] + s[2] * n[2],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut best_param = 0.0_f64;
    let mut best_normal = [1.0, 0.0, 0.0];
    let n_theta = 18;
    let n_phi = 36;
    for it in 0..=n_theta {
        let theta = 0.5 * PI * it as f64 / n_theta as f64;
        let st = theta.sin();
        let ct = theta.cos();
        for ip in 0..n_phi {
            let phi = 2.0 * PI * ip as f64 / n_phi as f64;
            let n = [st * phi.cos(), st * phi.sin(), ct];
            let t_max = traction(stress_max, n);
            let t_min = traction(stress_min, n);
            let sn_max = dot(t_max, n);
            let sn_min = dot(t_min, n);
            let tau_max = [
                t_max[0] - sn_max * n[0],
                t_max[1] - sn_max * n[1],
                t_max[2] - sn_max * n[2],
            ];
            let tau_min = [
                t_min[0] - sn_min * n[0],
                t_min[1] - sn_min * n[1],
                t_min[2] - sn_min * n[2],
            ];
            let dtau = [
                0.5 * (tau_max[0] - tau_min[0]),
                0.5 * (tau_max[1] - tau_min[1]),
                0.5 * (tau_max[2] - tau_min[2]),
            ];
            let tau_a = dot(dtau, dtau).sqrt();
            let param = tau_a + findley_k * sn_max.max(sn_min).max(0.0);
            if param > best_param {
                best_param = param;
                best_normal = n;
            }
        }
    }
    (best_param, best_normal)
}

pub fn weld_hot_spot_life(stress_range_pa: f64, fat_class_mpa: f64, slope_m: f64) -> f64 {
    if stress_range_pa <= 0.0 {
        return f64::INFINITY;
    }
    let fat_pa = fat_class_mpa * 1e6;
    2.0e6 * (fat_pa / stress_range_pa).powf(slope_m)
}

pub fn gamma_lanczos(z: f64) -> f64 {
    let p = [
        676.5203681218851,
        -1259.1392167224028,
        771.3234287776531,
        -176.6150291621406,
        12.507343278686905,
        -0.13857109526572012,
        9.984369578019572e-6,
        1.5056327351493116e-7,
    ];
    let z = z - 1.0;
    let mut x = 0.9999999999998099;
    for (i, &c) in p.iter().enumerate() {
        x += c / (z + (i + 1) as f64);
    }
    let t = z + p.len() as f64 - 0.5;
    (2.0 * PI).sqrt() * t.powf(z + 0.5) * (-t).exp() * x
}

pub fn vibration_damage_narrow_band(
    moments: SpectralMoments,
    exposure_time_s: f64,
    sn_c_range: f64,
    slope_m: f64,
) -> f64 {
    if moments.m0 <= 0.0 || moments.m2 <= 0.0 || exposure_time_s <= 0.0 {
        return 0.0;
    }
    let v0 = (moments.m2 / moments.m0).sqrt();
    let rms = moments.m0.sqrt();
    (v0 * exposure_time_s / sn_c_range)
        * (2.0 * 2.0_f64.sqrt() * rms).powf(slope_m)
        * gamma_lanczos(1.0 + 0.5 * slope_m)
}

pub fn vibration_damage_dirlik(
    moments: SpectralMoments,
    exposure_time_s: f64,
    sn_c_range: f64,
    slope_m: f64,
) -> f64 {
    if moments.m0 <= 0.0
        || moments.m1 <= 0.0
        || moments.m2 <= 0.0
        || moments.m4 <= 0.0
        || exposure_time_s <= 0.0
    {
        return 0.0;
    }
    let gamma = (moments.m2 / (moments.m0 * moments.m4).sqrt()).clamp(1e-6, 1.0);
    let xm = (moments.m1 / moments.m0) * (moments.m2 / moments.m4).sqrt();
    let d1 = 2.0 * (xm - gamma * gamma) / (1.0 + gamma * gamma);
    let r = (gamma - xm - d1 * d1) / (1.0 - gamma - d1 + d1 * d1).max(1e-12);
    let d2 = (1.0 - gamma - d1 + d1 * d1) / (1.0 - r).max(1e-12);
    let d3 = 1.0 - d1 - d2;
    let q = 1.25 * (gamma - d3 - d2 * r) / d1.max(1e-12);
    let vp = (moments.m4 / moments.m2).sqrt();
    let rms = moments.m0.sqrt();
    let term1 = d1 * q.abs().powf(slope_m) * gamma_lanczos(1.0 + slope_m);
    let term2 = 2.0_f64.sqrt().powf(slope_m)
        * gamma_lanczos(1.0 + 0.5 * slope_m)
        * (d2 * r.abs().powf(slope_m) + d3);
    ((vp * exposure_time_s / sn_c_range) * (2.0 * rms).powf(slope_m) * (term1 + term2)).max(0.0)
}

pub fn survival_life_factor(scatter_log10_std: f64, survival_probability: f64) -> f64 {
    let z = normal_quantile(survival_probability.clamp(0.01, 0.9999));
    10.0_f64.powf(-z * scatter_log10_std.max(0.0))
}

pub fn survival_life(median_cycles: f64, scatter_log10_std: f64, survival_probability: f64) -> f64 {
    if !median_cycles.is_finite() {
        return f64::INFINITY;
    }
    (median_cycles * survival_life_factor(scatter_log10_std, survival_probability)).max(1.0)
}

fn normal_quantile(p: f64) -> f64 {
    if (p - 0.5).abs() < 1e-12 {
        return 0.0;
    }
    let sign = if p > 0.5 { 1.0 } else { -1.0 };
    let q = if p > 0.5 { 1.0 - p } else { p };
    let t = (-2.0 * q.ln()).sqrt();
    let c0 = 2.515517;
    let c1 = 0.802853;
    let c2 = 0.010328;
    let d1 = 1.432788;
    let d2 = 0.189269;
    let d3 = 0.001308;
    sign * (t - (c0 + c1 * t + c2 * t * t) / (1.0 + d1 * t + d2 * t * t + d3 * t * t * t))
}

pub fn singular_corner_check(
    is_singular: bool,
    cause_label: &str,
    peak_stress_pa: f64,
) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "fatigue.singular-corner",
        1,
        "Refuse fatigue life predictions when the peak stress sits at a singular corner or support edge.",
        (),
        check_outcome(
            !is_singular,
            "Critical fatigue location is away from singular corners and support edges.",
            &format!(
                "Peak stress sits at a singular location ({cause_label}). Fatigue life at a singularity is mesh-dependent and refused; add a fillet or inspect a non-singular region."
            ),
            vec![measurement("peak_stress", "Pa", peak_stress_pa)],
        ),
    )
}

pub fn curve_source_check(source: Option<&str>) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "fatigue.curve-source",
        1,
        "Require a documented source for the fatigue curve or weld FAT class.",
        (),
        match source {
            Some(src) => CheckOutcome {
                verdict: Verdict::Pass,
                reason: format!("Fatigue curve source recorded: {src}"),
                evidence: Vec::new(),
            },
            None => CheckOutcome {
                verdict: Verdict::Warn,
                reason: "No source was given for the fatigue curve. Document the material test or standard class.".into(),
                evidence: Vec::new(),
            },
        },
    )
}

pub fn surface_size_source_check(
    surface_factor: Option<f64>,
    surface_source: Option<&str>,
    size_factor: Option<f64>,
    size_source: Option<&str>,
) -> Result<ReportCheck, ReportError> {
    let missing_surface = surface_factor.is_some() && surface_source.is_none();
    let missing_size = size_factor.is_some() && size_source.is_none();
    let ok = !missing_surface && !missing_size;
    ReportCheck::new(
        "fatigue.surface-size-source",
        1,
        "Require a source whenever surface finish or size modifying factors are applied.",
        (),
        CheckOutcome {
            verdict: if ok { Verdict::Pass } else { Verdict::Warn },
            reason: if ok {
                "Surface finish and size factors have documented sources or are unity.".into()
            } else {
                "Surface finish or size factor was specified without a source.".into()
            },
            evidence: vec![
                measurement("surface_factor", "1", surface_factor.unwrap_or(1.0)),
                measurement("size_factor", "1", size_factor.unwrap_or(1.0)),
            ],
        },
    )
}

pub fn scatter_reported_check(
    scatter_log10_std: Option<f64>,
    survival_probability: f64,
) -> Result<ReportCheck, ReportError> {
    let has_scatter = scatter_log10_std.is_some_and(|s| s > 0.0);
    ReportCheck::new(
        "fatigue.scatter-reported",
        1,
        "Verify that fatigue life includes scatter and a stated survival probability.",
        (),
        CheckOutcome {
            verdict: if has_scatter {
                Verdict::Pass
            } else {
                Verdict::Warn
            },
            reason: if has_scatter {
                format!(
                    "Fatigue life accounts for scatter at {:.1}% survival probability.",
                    survival_probability * 100.0
                )
            } else {
                "No fatigue scatter standard deviation was given; reported life is median (50% survival).".into()
            },
            evidence: vec![
                measurement("scatter_log10_std", "1", scatter_log10_std.unwrap_or(0.0)),
                measurement("survival_probability", "1", survival_probability),
            ],
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goodman_gerber_swt_ordering_and_basquin_life() {
        let mat = SnMaterial {
            sn_coefficient_pa: 1.0e9,
            sn_exponent: -0.1,
            ultimate_strength_pa: 600e6,
            endurance_limit_pa: Some(150e6),
            scatter_log10_std: 0.15,
        };
        let n_none = stress_life_cycles(200e6, 150e6, &mat, MeanStressModel::None, 1.0);
        let n_gerber = stress_life_cycles(200e6, 150e6, &mat, MeanStressModel::Gerber, 1.0);
        let n_goodman = stress_life_cycles(200e6, 150e6, &mat, MeanStressModel::Goodman, 1.0);
        let n_swt = stress_life_cycles(200e6, 150e6, &mat, MeanStressModel::Swt, 1.0);
        assert!(n_goodman < n_gerber && n_gerber < n_none);
        assert!(n_swt < n_none);
        let n95 = survival_life(n_none, mat.scatter_log10_std, 0.95);
        assert!(n95 < n_none);
    }

    #[test]
    fn rainflow_counts_nested_cycles_and_miner_sums_damage() {
        let hist = [0.0, 100.0, 20.0, 80.0, 0.0];
        let cycles = rainflow_count(&hist);
        assert!(
            cycles
                .iter()
                .any(|c| (c.range - 60.0).abs() < 1e-9 && c.count == 1.0)
        );
        assert!(cycles.iter().any(|c| (c.range - 100.0).abs() < 1e-9));
    }

    #[test]
    fn dirlik_approaches_narrow_band_for_narrow_spectrum() {
        let f0 = 100.0;
        let m0 = 1e14;
        let moments = SpectralMoments {
            m0,
            m1: m0 * f0,
            m2: m0 * f0 * f0,
            m4: m0 * f0.powi(4) * 1.0001,
        };
        let nb = vibration_damage_narrow_band(moments, 3600.0, 1e30, 3.0);
        let dk = vibration_damage_dirlik(moments, 3600.0, 1e30, 3.0);
        assert!((dk - nb).abs() / nb < 0.05, "dk={dk} nb={nb}");
    }

    #[test]
    fn neuber_reduces_to_elastic_when_yield_is_high() {
        let (s, e) = neuber_local_stress_strain(100e6, 2.0, 200e9, 1e12, 0.15);
        assert!((s - 200e6).abs() / 200e6 < 1e-4);
        assert!((e - 1e-3).abs() / 1e-3 < 1e-4);
    }

    #[test]
    fn weld_fat_class_exact_at_two_million_cycles() {
        let n = weld_hot_spot_life(80e6, 80.0, 3.0);
        assert!((n - 2.0e6).abs() < 1e-6);
    }

    #[test]
    fn neuber_and_goodman_match_hand_solutions_in_pascal() {
        let (stress, strain) = neuber_local_stress_strain(200e6, 2.0, 200e9, 1e9, 0.2);
        assert!((stress * strain - 800000.0).abs() < 1e-5);
        assert!((strain - stress / 200e9 - (stress / 1e9).powi(5)).abs() < 1e-12);
        let corrected = equivalent_stress_amplitude(120e6, 150e6, 600e6, MeanStressModel::Goodman);
        assert!((corrected - 160e6).abs() < 1e-6);
    }

    #[test]
    fn two_line_dirlik_range_damage_matches_integrated_density() {
        let moments = SpectralMoments {
            m0: 1.0,
            m1: 2.0,
            m2: 5.0,
            m4: 41.0,
        };
        let damage = vibration_damage_dirlik(moments, 1.0, 1.0, 3.0);
        assert!((damage - 56.683323415041635).abs() < 1e-9);
    }

    #[test]
    fn mathworks_reversal_sequence_counts_all_full_and_half_cycles() {
        let mut cycles =
            rainflow_count(&[-2., 1., -3., 5., -1., 3., -4., 4., -3., 1., -2., 3., 2., 6.]);
        for (range, mean, count) in [
            (3., -0.5, 0.5),
            (4., -1., 0.5),
            (4., 1., 1.),
            (8., 1., 0.5),
            (3., -0.5, 1.),
            (1., 2.5, 1.),
            (7., 0.5, 1.),
            (9., 0.5, 0.5),
            (10., 1., 0.5),
        ] {
            let expected = RainflowCycle { range, mean, count };
            let index = cycles.iter().position(|cycle| *cycle == expected).unwrap();
            cycles.swap_remove(index);
        }
        assert!(cycles.is_empty());
    }

    #[test]
    fn published_4340_notch_example_uses_amplitudes() {
        let (stress, strain) = neuber_local_stress_strain(300e6, 3.0, 200e9, 2050e6, 0.15);
        assert!((stress / 1e6 - 768.0).abs() < 1.0);
        assert!((strain - 0.00527).abs() < 1e-5);
    }

    #[test]
    fn strain_life_respects_mean_stress_model_and_sign() {
        let mat = EnMaterial {
            young_modulus_pa: 200e9,
            fatigue_strength_coeff_pa: 900e6,
            fatigue_strength_exp: -0.09,
            fatigue_ductility_coeff: 0.5,
            fatigue_ductility_exp: -0.6,
            cyclic_strength_coeff_pa: 1000e6,
            cyclic_hardening_exp: 0.15,
            scatter_log10_std: 0.0,
        };
        let n_zero = strain_life_cycles(250e6, 0.0, 1.0, &mat, MeanStressModel::None, 1.0);
        let n_none = strain_life_cycles(250e6, 150e6, 1.0, &mat, MeanStressModel::None, 1.0);
        assert_eq!(n_zero, n_none);
        let n_comp = strain_life_cycles(250e6, -150e6, 1.0, &mat, MeanStressModel::Goodman, 1.0);
        assert_eq!(n_zero, n_comp);
        let n_tens = strain_life_cycles(250e6, 150e6, 1.0, &mat, MeanStressModel::Goodman, 1.0);
        assert!(n_tens < n_none);
        let n_swt_tens = strain_life_cycles(250e6, 150e6, 1.0, &mat, MeanStressModel::Swt, 1.0);
        let n_swt_zero = strain_life_cycles(250e6, 0.0, 1.0, &mat, MeanStressModel::Swt, 1.0);
        assert!(n_swt_tens < n_swt_zero);
        let n_swt_comp = strain_life_cycles(250e6, -300e6, 1.0, &mat, MeanStressModel::Swt, 1.0);
        assert!(n_swt_comp.is_infinite());
    }

    #[test]
    fn findley_normalized_uniaxial_reversed_matches_amplitude() {
        let sigma_a = 200e6;
        let k = 0.3;
        let (fp, _) = critical_plane_findley(
            [sigma_a, 0.0, 0.0, 0.0, 0.0, 0.0],
            [-sigma_a, 0.0, 0.0, 0.0, 0.0, 0.0],
            k,
        );
        let eq = 2.0 * fp / ((1.0 + k * k).sqrt() + k);
        assert!((eq - sigma_a).abs() / sigma_a < 0.01);
    }
}
