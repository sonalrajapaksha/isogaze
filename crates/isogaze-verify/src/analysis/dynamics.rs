use crate::{CheckOutcome, ReportCheck, ReportError, Verdict, check_outcome, measurement};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PsdSample {
    pub frequency_hz: f64,
    pub value: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpectrumSample {
    pub frequency_hz: f64,
    pub acceleration_m_s2: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpectralMoments {
    pub m0: f64,
    pub m1: f64,
    pub m2: f64,
    pub m4: f64,
}

impl SpectralMoments {
    pub fn rms(self) -> f64 {
        self.m0.max(0.0).sqrt()
    }

    pub fn sigma(self, n: u32) -> f64 {
        f64::from(n) * self.rms()
    }
}

pub fn interpolate_log_log(points: &[PsdSample], freq_hz: f64) -> f64 {
    if points.is_empty() || !freq_hz.is_finite() || freq_hz <= 0.0 {
        return 0.0;
    }
    if freq_hz <= points[0].frequency_hz {
        return points[0].value.max(0.0);
    }
    let last = points[points.len() - 1];
    if freq_hz >= last.frequency_hz {
        return last.value.max(0.0);
    }
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if freq_hz >= a.frequency_hz && freq_hz <= b.frequency_hz {
            if a.value > 0.0 && b.value > 0.0 && a.frequency_hz > 0.0 && b.frequency_hz > 0.0 {
                let t = (freq_hz.ln() - a.frequency_hz.ln())
                    / (b.frequency_hz.ln() - a.frequency_hz.ln());
                return (a.value.ln() + t * (b.value.ln() - a.value.ln())).exp();
            }
            let t = (freq_hz - a.frequency_hz) / (b.frequency_hz - a.frequency_hz);
            return (a.value + t * (b.value - a.value)).max(0.0);
        }
    }
    0.0
}

pub fn interpolate_spectrum(points: &[SpectrumSample], freq_hz: f64) -> f64 {
    if points.is_empty() || !freq_hz.is_finite() || freq_hz <= 0.0 {
        return 0.0;
    }
    if freq_hz <= points[0].frequency_hz {
        return points[0].acceleration_m_s2.max(0.0);
    }
    let last = points[points.len() - 1];
    if freq_hz >= last.frequency_hz {
        return last.acceleration_m_s2.max(0.0);
    }
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if freq_hz >= a.frequency_hz && freq_hz <= b.frequency_hz {
            let t = (freq_hz - a.frequency_hz) / (b.frequency_hz - a.frequency_hz);
            return (a.acceleration_m_s2 + t * (b.acceleration_m_s2 - a.acceleration_m_s2))
                .max(0.0);
        }
    }
    0.0
}

pub fn build_random_frequency_grid(
    from_hz: f64,
    to_hz: f64,
    mode_frequencies_hz: &[f64],
    damping_ratio: f64,
    psd_points: &[PsdSample],
) -> Vec<f64> {
    let mut freqs = Vec::new();
    freqs.push(from_hz);
    freqs.push(to_hz);
    for p in psd_points {
        if p.frequency_hz > from_hz && p.frequency_hz < to_hz {
            freqs.push(p.frequency_hz);
        }
    }
    let base_points = 120usize;
    let log_from = from_hz.max(1e-9).ln();
    let log_to = to_hz.max(from_hz + 1e-9).ln();
    for i in 1..base_points {
        let t = i as f64 / base_points as f64;
        freqs.push((log_from + t * (log_to - log_from)).exp());
    }
    let zeta = damping_ratio.clamp(1e-4, 0.5);
    for &fn_hz in mode_frequencies_hz {
        if fn_hz <= 0.0 {
            continue;
        }
        let bw = fn_hz * zeta;
        let offsets = [
            -20.0, -12.0, -8.0, -5.0, -3.5, -2.5, -1.8, -1.3, -1.0, -0.75, -0.55, -0.4, -0.28,
            -0.18, -0.1, -0.05, 0.0, 0.05, 0.1, 0.18, 0.28, 0.4, 0.55, 0.75, 1.0, 1.3, 1.8, 2.5,
            3.5, 5.0, 8.0, 12.0, 20.0,
        ];
        for s in offsets {
            let f = fn_hz + s * bw;
            if f > from_hz && f < to_hz {
                freqs.push(f);
            }
        }
    }
    freqs.sort_by(f64::total_cmp);
    freqs.dedup_by(|a, b| (*a - *b).abs() <= 1e-11 * a.abs().max(1.0));
    freqs
}

pub fn modal_random_moments(
    mode_frequencies_hz: &[f64],
    modal_weights: &[f64],
    damping_ratio: f64,
    from_hz: f64,
    to_hz: f64,
    psd_points: &[PsdSample],
) -> SpectralMoments {
    let grid = build_random_frequency_grid(
        from_hz,
        to_hz,
        mode_frequencies_hz,
        damping_ratio,
        psd_points,
    );
    let mut m0 = 0.0;
    let mut m1 = 0.0;
    let mut m2 = 0.0;
    let mut m4 = 0.0;
    let eval_psd = |f: f64| -> f64 {
        let w = TAU * f;
        let mut re = 0.0;
        let mut im = 0.0;
        for (&fn_hz, &weight) in mode_frequencies_hz.iter().zip(modal_weights) {
            if fn_hz <= 0.0 || weight == 0.0 {
                continue;
            }
            let wn = TAU * fn_hz;
            let dr = wn * wn - w * w;
            let di = 2.0 * damping_ratio * wn * w;
            let denom = dr * dr + di * di;
            if denom > 0.0 {
                re += weight * dr / denom;
                im -= weight * di / denom;
            }
        }
        (re * re + im * im) * interpolate_log_log(psd_points, f)
    };
    let mut prev_f = grid[0];
    let mut prev_s = eval_psd(prev_f);
    for &f in &grid[1..] {
        let s = eval_psd(f);
        let df = f - prev_f;
        let f_mid_1 = 0.5 * (prev_f * prev_s + f * s);
        let f_mid_2 = 0.5 * (prev_f.powi(2) * prev_s + f.powi(2) * s);
        let f_mid_4 = 0.5 * (prev_f.powi(4) * prev_s + f.powi(4) * s);
        m0 += 0.5 * (prev_s + s) * df;
        m1 += f_mid_1 * df;
        m2 += f_mid_2 * df;
        m4 += f_mid_4 * df;
        prev_f = f;
        prev_s = s;
    }
    SpectralMoments { m0, m1, m2, m4 }
}

fn von_mises_squared([xx, yy, zz, xy, yz, zx]: [f64; 6]) -> f64 {
    0.5 * ((xx - yy).powi(2) + (yy - zz).powi(2) + (zz - xx).powi(2))
        + 3.0 * (xy * xy + yz * yz + zx * zx)
}

pub fn modal_random_stress_moments(
    mode_frequencies_hz: &[f64],
    modal_stresses: &[[f64; 6]],
    damping_ratio: f64,
    from_hz: f64,
    to_hz: f64,
    psd_points: &[PsdSample],
) -> ([SpectralMoments; 6], SpectralMoments) {
    let grid = build_random_frequency_grid(
        from_hz,
        to_hz,
        mode_frequencies_hz,
        damping_ratio,
        psd_points,
    );
    let zero = SpectralMoments {
        m0: 0.0,
        m1: 0.0,
        m2: 0.0,
        m4: 0.0,
    };
    let mut comp_moments = [zero; 6];
    let mut vm_moments = zero;
    let eval_psd = |f: f64| -> ([f64; 6], f64) {
        let w = TAU * f;
        let mut re = [0.0; 6];
        let mut im = [0.0; 6];
        for (&fn_hz, stress) in mode_frequencies_hz.iter().zip(modal_stresses) {
            if fn_hz <= 0.0 {
                continue;
            }
            let wn = TAU * fn_hz;
            let dr = wn * wn - w * w;
            let di = 2.0 * damping_ratio * wn * w;
            let denom = dr * dr + di * di;
            if denom > 0.0 {
                let hr = dr / denom;
                let hi = -di / denom;
                for ((r, i), &s) in re.iter_mut().zip(&mut im).zip(stress) {
                    *r += s * hr;
                    *i += s * hi;
                }
            }
        }
        let g = interpolate_log_log(psd_points, f);
        let comp = std::array::from_fn(|c| (re[c] * re[c] + im[c] * im[c]) * g);
        let vm = (von_mises_squared(re) + von_mises_squared(im)) * g;
        (comp, vm)
    };
    let accumulate = |moments: &mut SpectralMoments, prev_f: f64, prev_s: f64, f: f64, s: f64| {
        let df = f - prev_f;
        moments.m0 += 0.5 * (prev_s + s) * df;
        moments.m1 += 0.5 * (prev_f * prev_s + f * s) * df;
        moments.m2 += 0.5 * (prev_f.powi(2) * prev_s + f.powi(2) * s) * df;
        moments.m4 += 0.5 * (prev_f.powi(4) * prev_s + f.powi(4) * s) * df;
    };
    let mut prev_f = grid[0];
    let (mut prev_comp, mut prev_vm) = eval_psd(prev_f);
    for &f in &grid[1..] {
        let (comp, vm) = eval_psd(f);
        for ((moments, &prev), &curr) in comp_moments.iter_mut().zip(&prev_comp).zip(&comp) {
            accumulate(moments, prev_f, prev, f, curr);
        }
        accumulate(&mut vm_moments, prev_f, prev_vm, f, vm);
        prev_f = f;
        prev_comp = comp;
        prev_vm = vm;
    }
    (comp_moments, vm_moments)
}

pub fn cqc_correlation(fi_hz: f64, fj_hz: f64, zeta: f64) -> f64 {
    if fi_hz <= 0.0 || fj_hz <= 0.0 {
        return 0.0;
    }
    let r = fj_hz / fi_hz;
    let num = 8.0 * zeta * zeta * (1.0 + r) * r.powf(1.5);
    let den = (1.0 - r * r).powi(2) + 4.0 * zeta * zeta * r * (1.0 + r).powi(2);
    if den <= 0.0 {
        0.0
    } else {
        (num / den).clamp(0.0, 1.0)
    }
}

pub fn combine_srss(modal_responses: &[f64]) -> f64 {
    modal_responses.iter().map(|r| r * r).sum::<f64>().sqrt()
}

pub fn combine_cqc(modal_responses: &[f64], mode_frequencies_hz: &[f64], zeta: f64) -> f64 {
    let mut sum = 0.0;
    for (i, &ri) in modal_responses.iter().enumerate() {
        for (j, &rj) in modal_responses.iter().enumerate() {
            let rho = cqc_correlation(mode_frequencies_hz[i], mode_frequencies_hz[j], zeta);
            sum += rho * ri * rj;
        }
    }
    sum.max(0.0).sqrt()
}

pub fn modal_spectrum_response(
    mode_frequencies_hz: &[f64],
    modal_weights: &[f64],
    damping_ratio: f64,
    spectrum: &[SpectrumSample],
    use_cqc: bool,
) -> f64 {
    let modal_r: Vec<f64> = mode_frequencies_hz
        .iter()
        .zip(modal_weights)
        .map(|(&fn_hz, &w)| {
            if fn_hz <= 0.0 {
                return 0.0;
            }
            let wn = TAU * fn_hz;
            let sa = interpolate_spectrum(spectrum, fn_hz);
            w * sa / (wn * wn)
        })
        .collect();
    if use_cqc {
        combine_cqc(&modal_r, mode_frequencies_hz, damping_ratio)
    } else {
        combine_srss(&modal_r)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModalTransientHistory {
    pub times_s: Vec<f64>,
    pub coordinates: Vec<Vec<f64>>,
    pub velocities: Vec<Vec<f64>>,
    pub energy_balance_relative_error: f64,
}

pub fn integrate_modal_transient(
    mode_frequencies_hz: &[f64],
    damping_ratio: f64,
    duration_s: f64,
    time_step_s: f64,
    modal_force: impl Fn(usize, f64) -> f64,
) -> ModalTransientHistory {
    let steps = ((duration_s / time_step_s).round() as usize).max(1);
    let dt = duration_s / steps as f64;
    let n_modes = mode_frequencies_hz.len();
    let mut times_s = Vec::with_capacity(steps + 1);
    let mut coordinates = vec![Vec::with_capacity(steps + 1); n_modes];
    let mut velocities = vec![Vec::with_capacity(steps + 1); n_modes];
    for i in 0..=steps {
        times_s.push(i as f64 * dt);
    }

    for (m, &fn_hz) in mode_frequencies_hz.iter().enumerate() {
        let wn = TAU * fn_hz;
        let c = 2.0 * damping_ratio * wn;
        let k = wn * wn;
        let a0 = 4.0 / (dt * dt);
        let a1 = 2.0 / dt;
        let k_eff = k + a0 + a1 * c;

        let mut q = 0.0;
        let mut v = 0.0;
        let initial_force = modal_force(m, 0.0);
        let mut a = initial_force - c * v - k * q;
        coordinates[m].push(q);
        velocities[m].push(v);

        for step in 1..=steps {
            let t = step as f64 * dt;
            let f_curr = modal_force(m, t);
            let rhs = f_curr + (a0 * q + 4.0 / dt * v + a) + c * (a1 * q + v);
            let q_next = rhs / k_eff;
            let a_next = a0 * (q_next - q) - 4.0 / dt * v - a;
            let v_next = v + 0.5 * dt * (a + a_next);

            q = q_next;
            v = v_next;
            a = a_next;
            coordinates[m].push(q);
            velocities[m].push(v);
        }
    }
    let mut history = ModalTransientHistory {
        times_s,
        coordinates,
        velocities,
        energy_balance_relative_error: 0.0,
    };
    history.energy_balance_relative_error =
        history.work_error(mode_frequencies_hz, damping_ratio, modal_force);
    history
}

impl ModalTransientHistory {
    fn work_error(
        &self,
        frequencies: &[f64],
        damping: f64,
        force: impl Fn(usize, f64) -> f64,
    ) -> f64 {
        let mut worst = 0.0_f64;
        for (mode, &frequency) in frequencies.iter().enumerate() {
            let omega = TAU * frequency;
            let q = &self.coordinates[mode];
            let v = &self.velocities[mode];
            let mut work = 0.0;
            let mut loss = 0.0;
            let mut residual = 0.0_f64;
            let mut scale = 0.0_f64;
            let mut previous = force(mode, self.times_s[0]);
            for (i, times) in self.times_s.windows(2).enumerate() {
                let dt = times[1] - times[0];
                let next = force(mode, times[1]);
                let average_velocity = 0.5 * (v[i] + v[i + 1]);
                work += 0.5 * (previous + next) * (q[i + 1] - q[i]);
                loss += 2.0 * damping * omega * average_velocity.powi(2) * dt;
                let stored = 0.5 * (v[i + 1].powi(2) + (omega * q[i + 1]).powi(2));
                residual = residual.max((stored + loss - work).abs());
                scale = scale.max(work.abs()).max(stored + loss);
                previous = next;
            }
            if scale > 0.0 {
                worst = worst.max(residual / scale);
            }
        }
        worst
    }
}

pub fn transient_time_step(
    time_step_s: f64,
    highest_mode_hz: f64,
    min_steps_per_period: f64,
) -> Result<ReportCheck, ReportError> {
    let steps_per_period = if highest_mode_hz > 0.0 && time_step_s > 0.0 {
        1.0 / (highest_mode_hz * time_step_s)
    } else {
        f64::NAN
    };
    ReportCheck::new(
        "transient.time-step",
        1,
        "Require enough time steps per period of the highest active natural frequency.",
        min_steps_per_period,
        check_outcome(
            steps_per_period.is_finite() && steps_per_period >= min_steps_per_period,
            "The time step resolves the highest active natural frequency.",
            "The time step is too coarse for the highest active frequency. Reduce time_step_s so at least 10 steps fit in one period.",
            vec![
                measurement("time_step", "s", time_step_s),
                measurement("highest_mode", "Hz", highest_mode_hz),
                measurement("steps_per_period", "1", steps_per_period),
            ],
        ),
    )
}

pub fn damping_source_check(
    id: &'static str,
    damping_ratio: f64,
    source: Option<&str>,
) -> Result<ReportCheck, ReportError> {
    let evidence = vec![measurement("damping_ratio", "1", damping_ratio)];
    ReportCheck::new(
        id,
        1,
        "Require a stated source for the damping ratio.",
        (),
        match source {
            Some(source) => CheckOutcome {
                verdict: Verdict::Pass,
                reason: format!("The case names the source of the damping: {source}"),
                evidence,
            },
            None => CheckOutcome {
                verdict: Verdict::Warn,
                reason: "The case gives no source for the damping. Dynamic amplitudes depend directly on this value.".into(),
                evidence,
            },
        },
    )
}

pub fn transient_energy_balance(
    relative_error: f64,
    limit: f64,
) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "transient.energy-balance",
        1,
        "Compare external work with kinetic, strain and dissipated damping energy.",
        limit,
        check_outcome(
            relative_error.is_finite() && relative_error <= limit,
            "Transient work-energy balance holds within tolerance.",
            "Transient energy balance residual exceeds tolerance. Reduce the time step or check load history.",
            vec![measurement("energy_balance_error", "1", relative_error)],
        ),
    )
}

pub fn modes_cover_range_check(
    id: &'static str,
    highest_mode_hz: f64,
    target_hz: f64,
    min_ratio: f64,
) -> Result<ReportCheck, ReportError> {
    let ratio = highest_mode_hz / target_hz;
    ReportCheck::new(
        id,
        1,
        "Divide the highest computed natural frequency by the upper frequency of interest.",
        min_ratio,
        check_outcome(
            ratio.is_finite() && ratio >= min_ratio,
            "Computed modes cover the required frequency range.",
            "Too few modes were extracted for the frequency range. Increase modes in the frequency step.",
            vec![
                measurement("highest_mode", "Hz", highest_mode_hz),
                measurement("highest_mode_to_range", "1", ratio),
            ],
        ),
    )
}

pub fn effective_mass_fraction_check(
    id: &'static str,
    captured_fraction: f64,
    min_fraction: f64,
) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        id,
        1,
        "Check that the extracted modes capture enough effective modal mass along the excitation direction.",
        min_fraction,
        check_outcome(
            captured_fraction.is_finite() && captured_fraction >= min_fraction,
            "Extracted modes capture sufficient effective modal mass.",
            "Extracted modes miss too much effective mass along the excitation direction. Extract more modes.",
            vec![measurement(
                "effective_mass_fraction",
                "1",
                captured_fraction,
            )],
        ),
    )
}

pub fn psd_positive_check(min_psd: f64, max_psd: f64) -> Result<ReportCheck, ReportError> {
    ReportCheck::new(
        "random.psd-positive",
        1,
        "Verify the excitation PSD is nonnegative and contains nonzero energy.",
        0.0,
        check_outcome(
            min_psd.is_finite() && max_psd.is_finite() && min_psd >= 0.0 && max_psd > 0.0,
            "Input PSD is physically valid and nonzero.",
            "Input PSD has negative or zero energy across the range.",
            vec![
                measurement("min_psd", "(m/s^2)^2/Hz", min_psd),
                measurement("max_psd", "(m/s^2)^2/Hz", max_psd),
            ],
        ),
    )
}

pub fn small_amplitude_check(
    id: &'static str,
    amplitude_m: f64,
    size_m: f64,
    limit: f64,
) -> Result<ReportCheck, ReportError> {
    let ratio = amplitude_m / size_m;
    ReportCheck::new(
        id,
        1,
        "Divide the peak dynamic displacement by the largest model dimension.",
        limit,
        check_outcome(
            ratio.is_finite() && ratio <= limit,
            "Dynamic displacement stays within small-amplitude linear theory.",
            "Dynamic displacement is too large for linear modal superposition.",
            vec![
                measurement("peak_displacement", "m", amplitude_m),
                measurement("amplitude_to_size", "1", ratio),
            ],
        ),
    )
}

pub fn prestressed_equilibrium_check(
    net_force_n: f64,
    force_scale_n: f64,
    tolerance: f64,
) -> Result<ReportCheck, ReportError> {
    let ratio = if force_scale_n > 0.0 && force_scale_n.is_finite() {
        net_force_n / force_scale_n
    } else if force_scale_n == 0.0 && net_force_n == 0.0 {
        0.0
    } else {
        f64::INFINITY
    };
    ReportCheck::new(
        "prestressed.preload-equilibrium",
        1,
        "Verify force balance of the preload static step before modal extraction.",
        tolerance,
        check_outcome(
            net_force_n >= 0.0 && ratio.is_finite() && ratio <= tolerance,
            "Preload static step is in equilibrium.",
            "Preload static step has an excessive force imbalance.",
            vec![
                measurement("net_force", "N", net_force_n),
                measurement("force_scale", "N", force_scale_n),
            ],
        ),
    )
}

pub fn critical_speed_margin_check(
    operating_hz: Option<f64>,
    frequencies_hz: &[f64],
    min_separation: f64,
) -> Result<ReportCheck, ReportError> {
    let Some(op_hz) = operating_hz else {
        return ReportCheck::new(
            "prestressed.critical-speed-margin",
            1,
            "Check separation between operating rotational speed and natural frequencies.",
            min_separation,
            CheckOutcome {
                verdict: Verdict::NotApplicable,
                reason: "No operating rotational speed was specified.".into(),
                evidence: Vec::new(),
            },
        );
    };
    let nearest_margin = frequencies_hz
        .iter()
        .filter(|&&f| f > 0.0)
        .map(|&f| (f - op_hz).abs() / f)
        .fold(f64::INFINITY, f64::min);
    ReportCheck::new(
        "prestressed.critical-speed-margin",
        1,
        "Check separation between operating rotational speed and natural frequencies.",
        min_separation,
        check_outcome(
            nearest_margin.is_finite() && nearest_margin >= min_separation,
            "Operating speed has adequate separation from critical speeds.",
            "Operating speed lies dangerously close to a critical speed.",
            vec![
                measurement("operating_speed", "Hz", op_hz),
                measurement("nearest_critical_margin", "1", nearest_margin),
            ],
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdof_random_vibration_matches_miles_equation() {
        let fn_hz = 50.0;
        let zeta = 0.02;
        let s0 = 1.0;
        let psd = [
            PsdSample {
                frequency_hz: 1.0,
                value: s0,
            },
            PsdSample {
                frequency_hz: 500.0,
                value: s0,
            },
        ];
        let moments = modal_random_moments(&[fn_hz], &[1.0], zeta, 1.0, 500.0, &psd);
        let wn = TAU * fn_hz;
        let exact_rms = (s0 / (8.0 * zeta * wn.powi(3))).sqrt();
        let rel_err = (moments.rms() - exact_rms).abs() / exact_rms;
        assert!(rel_err < 0.01, "rel_err={rel_err}");
        assert!((moments.sigma(3) - 3.0 * moments.rms()).abs() < 1e-15);
    }

    #[test]
    fn cqc_equals_srss_for_well_separated_modes_and_sums_for_identical_modes() {
        assert!((cqc_correlation(10.0, 10.0, 0.05) - 1.0).abs() < 1e-12);
        assert!(cqc_correlation(10.0, 100.0, 0.02) < 0.01);
        let srss = combine_srss(&[3.0, 4.0]);
        assert!((srss - 5.0).abs() < 1e-12);
        let cqc_same = combine_cqc(&[3.0, 4.0], &[50.0, 50.0], 0.05);
        assert!((cqc_same - 7.0).abs() < 1e-12);
    }

    #[test]
    fn sdof_step_transient_matches_exact_overshoot_and_energy_balance() {
        let fn_hz = 10.0;
        let wn = TAU * fn_hz;
        let f0 = 100.0;
        let hist = integrate_modal_transient(&[fn_hz], 0.0, 0.2, 0.0005, |_, _| f0);
        let peak = hist.coordinates[0].iter().copied().fold(0.0, f64::max);
        let exact_peak = 2.0 * f0 / (wn * wn);
        assert!((peak - exact_peak).abs() / exact_peak < 0.005);
        assert!(hist.energy_balance_relative_error < 1e-3);
    }

    #[test]
    fn step_response_converges_quadratically_at_quarter_period() {
        let mut previous = f64::INFINITY;
        for subdivisions in [20, 40, 80, 160] {
            let dt = 1.0 / subdivisions as f64;
            let history = integrate_modal_transient(&[1.0], 0.0, 0.25, dt, |_, _| TAU * TAU);
            let error = (history.coordinates[0].last().unwrap() - 1.0).abs();
            assert!(error > 0.0 && error < previous / 3.8);
            previous = error;
        }
        assert!(previous < 0.00021);
    }

    #[test]
    fn spectrum_converts_pseudo_acceleration_to_relative_displacement() {
        let spectrum = [2.0, 8.0].map(|frequency_hz| SpectrumSample {
            frequency_hz,
            acceleration_m_s2: 12.0,
        });
        for use_cqc in [false, true] {
            let response = modal_spectrum_response(&[4.0], &[-2.0], 0.05, &spectrum, use_cqc);
            assert!((response - 24.0 / (4.0 * TAU).powi(2)).abs() < 1e-12);
        }
    }

    #[test]
    fn field_work_detects_wrong_damping_and_wrong_clock() {
        let force = |_: usize, _: f64| 100.0;
        let mut history = integrate_modal_transient(&[10.0], 0.05, 0.3, 0.0005, force);
        assert!(history.energy_balance_relative_error < 1e-8);
        assert!(history.work_error(&[10.0], 0.0, force) > 0.1);
        for time in &mut history.times_s {
            *time *= 2.0;
        }
        assert!(history.work_error(&[10.0], 0.05, force) > 0.1);
    }

    #[test]
    fn close_opposed_modes_cancel_only_with_cqc() {
        let spectrum = [10.0, 10.1].map(|frequency_hz| SpectrumSample {
            frequency_hz,
            acceleration_m_s2: 1.0,
        });
        let weights = [1.0, -1.0201];
        let response = |cqc| modal_spectrum_response(&[10.0, 10.1], &weights, 0.05, &spectrum, cqc);
        let first = 1.0 / (TAU * 10.0).powi(2);
        assert!((response(true) / first - 0.14011549695225287).abs() < 1e-12);
        assert!((response(false) / first - 2.0_f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn equal_damping_cqc_preserves_response_signs() {
        let rho = 0.16563466499998458;
        for (responses, expected) in [
            ([3.0, 4.0], 25.0 + 24.0 * rho),
            ([3.0, -4.0], 25.0 - 24.0 * rho),
        ] {
            let combined = combine_cqc(&responses, &[10.0, 8.0], 0.05);
            assert!((combined.powi(2) - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn random_von_mises_psd_includes_normal_stress_cross_terms() {
        let psd = [
            PsdSample {
                frequency_hz: 1.0,
                value: 1.0,
            },
            PsdSample {
                frequency_hz: 200.0,
                value: 1.0,
            },
        ];
        let (hydro_comp, hydro_vm) = modal_random_stress_moments(
            &[50.0],
            &[[100.0, 100.0, 100.0, 0.0, 0.0, 0.0]],
            0.02,
            1.0,
            200.0,
            &psd,
        );
        assert!(hydro_comp[0].m0 > 0.0);
        assert_eq!(hydro_vm.m0, 0.0);

        let (eq_comp, eq_vm) = modal_random_stress_moments(
            &[50.0],
            &[[100.0, 100.0, 0.0, 0.0, 0.0, 0.0]],
            0.02,
            1.0,
            200.0,
            &psd,
        );
        assert!((eq_vm.rms() - eq_comp[0].rms()).abs() <= 1e-12 * eq_comp[0].rms());

        let (opp_comp, opp_vm) = modal_random_stress_moments(
            &[50.0],
            &[[100.0, -100.0, 0.0, 0.0, 0.0, 0.0]],
            0.02,
            1.0,
            200.0,
            &psd,
        );
        let expected_opp = 3.0_f64.sqrt() * opp_comp[0].rms();
        assert!((opp_vm.rms() - expected_opp).abs() <= 1e-12 * expected_opp);
    }
}
