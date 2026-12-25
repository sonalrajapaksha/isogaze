use super::{
    CurvePoint, MaterialKind, MaterialRank, MaterialRecord, MaterialValue, PropertyCurve,
    ValidRange, ValueProvenance,
};
use std::collections::BTreeMap;

const LICENSE_NIST_NON_SRD: &str = "NIST non-SRD work (17 U.S.C. 105, not subject to copyright in the United States; foreign copyright may apply; https://www.nist.gov/open/license)";
const LICENSE_US_GOV_1976: &str = "U.S. Government work (17 U.S.C. 105, NASA-TM-X-74335 / NOAA-S/T 76-1562); typical estimates carry no third-party copyrighted data";
const LICENSE_FORMULA_AND_ESTIMATE: &str = "Density computed from published mathematical formula (Tanaka et al., Metrologia 38:301-309, 2001); other values are unverified typical estimates with no third-party copyrighted data";
const LICENSE_ESTIMATE_ONLY: &str =
    "No third-party copyrighted data (unverified typical engineering estimates only)";
const ESTIMATE_SOURCE: &str =
    "Typical engineering estimate (not verified against a primary standard table)";
const ESTIMATE_SCATTER: &str = "Unverified typical value; do not use for strength claims";

const URL_NIST_6061: &str =
    "https://trc.nist.gov/cryogenics/materials/6061%20Aluminum/6061_T6Aluminum_rev.htm";
const URL_NIST_304: &str =
    "https://trc.nist.gov/cryogenics/materials/304Stainless/304Stainless_rev.htm";
const URL_NIST_TI64: &str = "https://trc.nist.gov/cryogenics/materials/Ti6Al4V/Ti6Al4V_rev.htm";
const URL_US_STD_ATMOS_1976: &str = "https://ntrs.nasa.gov/citations/19770009539";
const URL_TANAKA_2001: &str = "https://doi.org/10.1088/0026-1394/38/4/3";

fn eval_poly4(c: [f64; 5], t: f64) -> f64 {
    c[0] + t * (c[1] + t * (c[2] + t * (c[3] + t * c[4])))
}

fn eval_log10_poly(c: &[f64], t: f64) -> f64 {
    let x = t.log10();
    let mut sum = 0.0;
    let mut pow = 1.0;
    for &coef in c {
        sum += coef * pow;
        pow *= x;
    }
    10.0_f64.powf(sum)
}

fn sample_points(temps: &[f64], f: impl Fn(f64) -> f64) -> Vec<(f64, f64)> {
    temps.iter().map(|&t| (t, f(t))).collect()
}

fn air_density_1976(t_k: f64) -> f64 {
    let p0 = 101_325.0;
    let r_specific = 8314.32 / 28.9644;
    p0 / (r_specific * t_k)
}

fn air_dynamic_viscosity_1976(t_k: f64) -> f64 {
    let beta = 1.458e-6;
    let s = 110.4;
    beta * t_k.powf(1.5) / (t_k + s)
}

fn water_density_tanaka_2001(t_k: f64) -> f64 {
    let t_c = t_k - 273.15;
    let a1 = -3.983035;
    let a2 = 301.797;
    let a3 = 522_528.9;
    let a4 = 69.34881;
    let a5 = 999.974950;
    a5 * (1.0 - (t_c + a1).powi(2) * (t_c + a2) / (a3 * (t_c + a4)))
}

fn prov(
    source: &str,
    license: &str,
    condition: &str,
    thickness_m: Option<[f64; 2]>,
    temp_k: [f64; 2],
    scatter: &str,
    rank: MaterialRank,
) -> ValueProvenance {
    ValueProvenance {
        source: source.into(),
        license: license.into(),
        condition: condition.into(),
        thickness_range_m: thickness_m.map(|[a, b]| ValidRange::new(a, b, "m")),
        temperature_range_k: ValidRange::new(temp_k[0], temp_k[1], "K"),
        scatter: scatter.into(),
        rank,
    }
}

fn est_prov(condition: &str, temp_k: [f64; 2]) -> ValueProvenance {
    prov(
        ESTIMATE_SOURCE,
        LICENSE_ESTIMATE_ONLY,
        condition,
        None,
        temp_k,
        ESTIMATE_SCATTER,
        MaterialRank::Estimate,
    )
}

fn val(
    value: f64,
    unit: &str,
    is_lower_bound: bool,
    valid_range: ValidRange,
    provenance: ValueProvenance,
) -> MaterialValue {
    MaterialValue {
        value,
        unit: unit.into(),
        is_lower_bound,
        valid_range,
        provenance,
    }
}

#[allow(clippy::too_many_arguments)]
fn curve(
    name: &str,
    x_quantity: &str,
    x_unit: &str,
    y_quantity: &str,
    y_unit: &str,
    pts: &[(f64, f64)],
    fit_error: Option<&str>,
    provenance: ValueProvenance,
) -> PropertyCurve {
    let min_x = pts.first().map(|p| p.0).unwrap_or(0.0);
    let max_x = pts.last().map(|p| p.0).unwrap_or(0.0);
    PropertyCurve {
        name: name.into(),
        x_quantity: x_quantity.into(),
        x_unit: x_unit.into(),
        y_quantity: y_quantity.into(),
        y_unit: y_unit.into(),
        points: pts.iter().map(|&(x, y)| CurvePoint { x, y }).collect(),
        valid_x_range: ValidRange::new(min_x, max_x, x_unit),
        fit_error: fit_error.map(str::to_owned),
        provenance,
    }
}

pub fn builtin_library() -> Vec<MaterialRecord> {
    vec![
        al_6061_t6(),
        al_7075_t6(),
        steel_4130_norm(),
        steel_a36(),
        ss_304_annealed(),
        ti_6al_4v_annealed(),
        cfrp_ud_estimate(),
        elastomer_neohooke_estimate(),
        polymer_foam_estimate(),
        ni_alloy_creep_estimate(),
        water_liquid(),
        air_dry_std(),
    ]
}

pub fn find_builtin(id: &str) -> Option<MaterialRecord> {
    builtin_library().into_iter().find(|m| m.id == id)
}

fn al_6061_t6() -> MaterialRecord {
    let cond = "6061-T6 aluminum (UNS A96061), room temperature nominal 293 K";
    let e_coef = [
        7.771221e1,
        1.030646e-2,
        -2.924100e-4,
        8.993600e-7,
        -1.070900e-9,
    ];
    let k_coef = [
        0.07918, 1.0957, -0.07277, 0.08084, 0.02803, -0.09464, 0.04179, -0.00571, 0.0,
    ];
    let cp_coef = [
        46.6467, -314.292, 866.662, -1298.3, 1162.27, -637.795, 210.351, -38.3094, 2.96344,
    ];

    let p_e = prov(
        &format!(
            "NIST Cryogenic Material Properties, 6061-T6 Aluminum (GPa converted to Pa, equation range 2-295 K): {URL_NIST_6061}"
        ),
        LICENSE_NIST_NON_SRD,
        cond,
        None,
        [2.0, 295.0],
        "1% curve fit error relative to data (per NIST page)",
        MaterialRank::Standard,
    );
    let p_k = prov(
        &format!(
            "NIST Cryogenic Material Properties, 6061-T6 Aluminum (W/(m*K), equation range 1-300 K): {URL_NIST_6061}"
        ),
        LICENSE_NIST_NON_SRD,
        cond,
        None,
        [4.0, 300.0],
        "0.5% curve fit error relative to data (per NIST page)",
        MaterialRank::Standard,
    );
    let p_cp = prov(
        &format!(
            "NIST Cryogenic Material Properties, 6061-T6 Aluminum (J/(kg*K), equation range 4-300 K): {URL_NIST_6061}"
        ),
        LICENSE_NIST_NON_SRD,
        cond,
        None,
        [4.0, 300.0],
        "5% curve fit error relative to data (per NIST page)",
        MaterialRank::Standard,
    );
    let p_est = est_prov(cond, [273.15, 373.15]);

    let e_pts = sample_points(&[20.0, 77.0, 150.0, 200.0, 250.0, 293.0, 295.0], |t| {
        eval_poly4(e_coef, t) * 1e9
    });
    let k_pts = sample_points(&[20.0, 77.0, 150.0, 200.0, 250.0, 293.0, 300.0], |t| {
        eval_log10_poly(&k_coef, t)
    });

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(
            eval_poly4(e_coef, 293.0) * 1e9,
            "Pa",
            false,
            ValidRange::new(2.0, 295.0, "K"),
            p_e.clone(),
        ),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(
            0.33,
            "1",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(
            2700.0,
            "kg/m^3",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(
            241.0e6,
            "Pa",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(
            290.0e6,
            "Pa",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(
            eval_log10_poly(&k_coef, 293.0),
            "W/(m*K)",
            false,
            ValidRange::new(4.0, 300.0, "K"),
            p_k.clone(),
        ),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(
            eval_log10_poly(&cp_coef, 293.0),
            "J/(kg*K)",
            false,
            ValidRange::new(4.0, 300.0, "K"),
            p_cp,
        ),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(
            23.6e-6,
            "1/K",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );

    let curves = vec![
        curve(
            "young_modulus_vs_temperature",
            "temperature",
            "K",
            "young_modulus",
            "Pa",
            &e_pts,
            Some("1% relative to data (NIST Cryogenic polynomial)"),
            p_e,
        ),
        curve(
            "thermal_conductivity_vs_temperature",
            "temperature",
            "K",
            "thermal_conductivity",
            "W/(m*K)",
            &k_pts,
            Some("0.5% relative to data (NIST Cryogenic log10 polynomial)"),
            p_k,
        ),
        curve(
            "plasticity_true_stress_strain",
            "plastic_strain",
            "1",
            "true_stress",
            "Pa",
            &[
                (0.0, 241.0e6),
                (0.005, 258.0e6),
                (0.02, 278.0e6),
                (0.05, 298.0e6),
                (0.08, 310.0e6),
            ],
            None,
            p_est,
        ),
    ];

    MaterialRecord {
        id: "al-6061-t6".into(),
        name: "Aluminum 6061-T6".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: format!(
            "NIST Cryogenic database for E, k, cp ({URL_NIST_6061}); other properties are unverified typical estimates"
        ),
        license: LICENSE_NIST_NON_SRD.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves,
    }
}

fn al_7075_t6() -> MaterialRecord {
    let cond = "Aluminum 7075-T6, room temperature typical estimate";
    let t_range = [273.15, 373.15];
    let p_est = est_prov(cond, t_range);
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(71.7e9, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.33, "1", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(2810.0, "kg/m^3", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(455.0e6, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(524.0e6, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(130.0, "W/(m*K)", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(960.0, "J/(kg*K)", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(23.4e-6, "1/K", false, tr, p_est.clone()),
    );

    let curves = vec![curve(
        "plasticity_true_stress_strain",
        "plastic_strain",
        "1",
        "true_stress",
        "Pa",
        &[
            (0.0, 455.0e6),
            (0.01, 490.0e6),
            (0.03, 528.0e6),
            (0.06, 552.0e6),
        ],
        None,
        p_est,
    )];

    MaterialRecord {
        id: "al-7075-t6".into(),
        name: "Aluminum 7075-T6".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: ESTIMATE_SOURCE.into(),
        license: LICENSE_ESTIMATE_ONLY.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves,
    }
}

fn steel_4130_norm() -> MaterialRecord {
    let cond = "AISI 4130 normalized steel, room temperature typical estimate";
    let t_range = [273.15, 373.15];
    let p_est = est_prov(cond, t_range);
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(200.0e9, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.29, "1", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(7850.0, "kg/m^3", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(483.0e6, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(621.0e6, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(42.7, "W/(m*K)", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(477.0, "J/(kg*K)", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(11.3e-6, "1/K", false, tr, p_est.clone()),
    );

    let curves = vec![curve(
        "plasticity_true_stress_strain",
        "plastic_strain",
        "1",
        "true_stress",
        "Pa",
        &[
            (0.0, 483.0e6),
            (0.01, 535.0e6),
            (0.04, 610.0e6),
            (0.10, 675.0e6),
        ],
        None,
        p_est,
    )];

    MaterialRecord {
        id: "steel-4130-norm".into(),
        name: "AISI 4130 Steel (Normalized)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: ESTIMATE_SOURCE.into(),
        license: LICENSE_ESTIMATE_ONLY.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves,
    }
}

fn steel_a36() -> MaterialRecord {
    let cond = "Structural carbon steel A36, room temperature typical estimate";
    let t_range = [273.15, 373.15];
    let p_est = est_prov(cond, t_range);
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(200.0e9, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.30, "1", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(7850.0, "kg/m^3", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(250.0e6, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(400.0e6, "Pa", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(50.0, "W/(m*K)", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(490.0, "J/(kg*K)", false, tr.clone(), p_est.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(12.0e-6, "1/K", false, tr, p_est.clone()),
    );

    let curves = vec![curve(
        "plasticity_true_stress_strain",
        "plastic_strain",
        "1",
        "true_stress",
        "Pa",
        &[
            (0.0, 250.0e6),
            (0.015, 255.0e6),
            (0.05, 340.0e6),
            (0.15, 445.0e6),
        ],
        None,
        p_est,
    )];

    MaterialRecord {
        id: "steel-a36".into(),
        name: "Structural Steel A36".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: ESTIMATE_SOURCE.into(),
        license: LICENSE_ESTIMATE_ONLY.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves,
    }
}

fn ss_304_annealed() -> MaterialRecord {
    let cond = "AISI 304 stainless steel (UNS S30400), room temperature nominal 293 K";
    let e_coef = [
        2.100593e2,
        1.534883e-1,
        -1.617390e-3,
        5.117060e-6,
        -6.154600e-9,
    ];
    let k_coef = [
        -1.4087, 1.3982, 0.2543, -0.6260, 0.2334, 0.4256, -0.4658, 0.1650, -0.0199,
    ];
    let cp_coef = [
        22.0061, -127.5528, 303.647, -381.0098, 274.0328, -112.9212, 24.7593, -2.239153, 0.0,
    ];

    let p_e = prov(
        &format!(
            "NIST Cryogenic Material Properties, 304 Stainless (GPa converted to Pa, equation range 57-293 K): {URL_NIST_304}"
        ),
        LICENSE_NIST_NON_SRD,
        cond,
        None,
        [57.0, 293.0],
        "1% curve fit error relative to data (per NIST page)",
        MaterialRank::Standard,
    );
    let p_k = prov(
        &format!(
            "NIST Cryogenic Material Properties, 304 Stainless (W/(m*K), equation range 1-300 K): {URL_NIST_304}"
        ),
        LICENSE_NIST_NON_SRD,
        cond,
        None,
        [4.0, 300.0],
        "2% curve fit error relative to data (per NIST page)",
        MaterialRank::Standard,
    );
    let p_cp = prov(
        &format!(
            "NIST Cryogenic Material Properties, 304 Stainless (J/(kg*K), equation range 4-300 K): {URL_NIST_304}"
        ),
        LICENSE_NIST_NON_SRD,
        cond,
        None,
        [4.0, 300.0],
        "5% curve fit error relative to data (per NIST page)",
        MaterialRank::Standard,
    );
    let p_est = est_prov(cond, [273.15, 373.15]);

    let e_pts = sample_points(&[57.0, 77.0, 150.0, 200.0, 250.0, 293.0], |t| {
        eval_poly4(e_coef, t) * 1e9
    });
    let k_pts = sample_points(&[20.0, 77.0, 150.0, 200.0, 250.0, 293.0, 300.0], |t| {
        eval_log10_poly(&k_coef, t)
    });

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(
            eval_poly4(e_coef, 293.0) * 1e9,
            "Pa",
            false,
            ValidRange::new(57.0, 293.0, "K"),
            p_e.clone(),
        ),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(
            0.29,
            "1",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(
            8000.0,
            "kg/m^3",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(
            205.0e6,
            "Pa",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(
            515.0e6,
            "Pa",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(
            eval_log10_poly(&k_coef, 293.0),
            "W/(m*K)",
            false,
            ValidRange::new(4.0, 300.0, "K"),
            p_k.clone(),
        ),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(
            eval_log10_poly(&cp_coef, 293.0),
            "J/(kg*K)",
            false,
            ValidRange::new(4.0, 300.0, "K"),
            p_cp,
        ),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(
            17.2e-6,
            "1/K",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );

    let curves = vec![
        curve(
            "young_modulus_vs_temperature",
            "temperature",
            "K",
            "young_modulus",
            "Pa",
            &e_pts,
            Some("1% relative to data (NIST Cryogenic polynomial)"),
            p_e,
        ),
        curve(
            "thermal_conductivity_vs_temperature",
            "temperature",
            "K",
            "thermal_conductivity",
            "W/(m*K)",
            &k_pts,
            Some("2% relative to data (NIST Cryogenic log10 polynomial)"),
            p_k,
        ),
        curve(
            "plasticity_true_stress_strain",
            "plastic_strain",
            "1",
            "true_stress",
            "Pa",
            &[
                (0.0, 205.0e6),
                (0.02, 285.0e6),
                (0.10, 460.0e6),
                (0.25, 620.0e6),
            ],
            None,
            p_est,
        ),
    ];

    MaterialRecord {
        id: "ss-304-annealed".into(),
        name: "AISI 304 Stainless Steel (Annealed)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: format!(
            "NIST Cryogenic database for E, k, cp ({URL_NIST_304}); other properties are unverified typical estimates"
        ),
        license: LICENSE_NIST_NON_SRD.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves,
    }
}

fn ti_6al_4v_annealed() -> MaterialRecord {
    let cond = "Ti-6Al-4V (UNS R56400), room temperature nominal 293 K";
    let k_coef = [
        -5107.8774, 19240.422, -30789.064, 27134.756, -14226.379, 4438.2154, -763.07767, 55.796592,
        0.0,
    ];
    let p_k = prov(
        &format!(
            "NIST Cryogenic Material Properties, Ti-6Al-4V (W/(m*K), equation range 20-300 K): {URL_NIST_TI64}"
        ),
        LICENSE_NIST_NON_SRD,
        cond,
        None,
        [23.0, 300.0],
        "2% curve fit error relative to data (per NIST page)",
        MaterialRank::Standard,
    );
    let p_est = est_prov(cond, [273.15, 373.15]);
    let k_pts = sample_points(&[23.0, 77.0, 150.0, 200.0, 250.0, 293.0, 300.0], |t| {
        eval_log10_poly(&k_coef, t)
    });

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(
            110.3e9,
            "Pa",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(
            0.31,
            "1",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(
            4430.0,
            "kg/m^3",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(
            827.0e6,
            "Pa",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(
            896.0e6,
            "Pa",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(
            eval_log10_poly(&k_coef, 293.0),
            "W/(m*K)",
            false,
            ValidRange::new(23.0, 300.0, "K"),
            p_k.clone(),
        ),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(
            526.0,
            "J/(kg*K)",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(
            8.6e-6,
            "1/K",
            false,
            ValidRange::new(273.15, 373.15, "K"),
            p_est.clone(),
        ),
    );

    let curves = vec![
        curve(
            "thermal_conductivity_vs_temperature",
            "temperature",
            "K",
            "thermal_conductivity",
            "W/(m*K)",
            &k_pts,
            Some("2% relative to data (NIST Cryogenic log10 polynomial)"),
            p_k,
        ),
        curve(
            "plasticity_true_stress_strain",
            "plastic_strain",
            "1",
            "true_stress",
            "Pa",
            &[
                (0.0, 827.0e6),
                (0.01, 865.0e6),
                (0.04, 920.0e6),
                (0.08, 960.0e6),
            ],
            None,
            p_est,
        ),
    ];

    MaterialRecord {
        id: "ti-6al-4v-annealed".into(),
        name: "Ti-6Al-4V (Annealed)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: format!(
            "NIST Cryogenic database for k ({URL_NIST_TI64}); other properties are unverified typical estimates"
        ),
        license: LICENSE_NIST_NON_SRD.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves,
    }
}

fn water_liquid() -> MaterialRecord {
    let cond = "Pure air-free liquid water (VSMOW) at 101.325 kPa, nominal 293.15 K";
    let p_rho = prov(
        &format!(
            "Computed from CIPM formula, Tanaka et al., Metrologia 38(4):301-309 (2001), 0-40 C: {URL_TANAKA_2001}"
        ),
        LICENSE_FORMULA_AND_ESTIMATE,
        cond,
        None,
        [273.15, 313.15],
        "Published CIPM formula for air-free VSMOW water at 101.325 kPa",
        MaterialRank::Standard,
    );
    let nominal = ValidRange::new(293.15, 293.15, "K");
    let p_est = est_prov(cond, nominal.as_array());

    let rho_pts = sample_points(
        &[273.15, 278.15, 283.15, 293.15, 303.15, 313.15],
        water_density_tanaka_2001,
    );

    let mut properties = BTreeMap::new();
    properties.insert(
        "density_kg_m3".into(),
        val(
            water_density_tanaka_2001(293.15),
            "kg/m^3",
            false,
            ValidRange::new(273.15, 313.15, "K"),
            p_rho.clone(),
        ),
    );
    properties.insert(
        "kinematic_viscosity_m2_s".into(),
        val(1.004e-6, "m^2/s", false, nominal.clone(), p_est.clone()),
    );
    properties.insert(
        "dynamic_viscosity_pa_s".into(),
        val(1.002e-3, "Pa*s", false, nominal.clone(), p_est.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(0.598, "W/(m*K)", false, nominal.clone(), p_est.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(4184.0, "J/(kg*K)", false, nominal.clone(), p_est.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(2.07e-4, "1/K", false, nominal, p_est),
    );

    let curves = vec![curve(
        "density_vs_temperature",
        "temperature",
        "K",
        "density",
        "kg/m^3",
        &rho_pts,
        None,
        p_rho,
    )];

    MaterialRecord {
        id: "water-liquid".into(),
        name: "Water (Liquid, 1 atm)".into(),
        kind: MaterialKind::Fluid,
        default_condition: cond.into(),
        source_summary: format!(
            "Density computed from Tanaka et al. (2001) CIPM formula ({URL_TANAKA_2001}); transport properties are unverified typical estimates"
        ),
        license: LICENSE_FORMULA_AND_ESTIMATE.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves,
    }
}

fn air_dry_std() -> MaterialRecord {
    let cond = "Dry air at 101.325 kPa, nominal 293.15 K";
    let t_range = [223.15, 473.15];
    let p_1976 = prov(
        &format!(
            "Computed from U.S. Standard Atmosphere, 1976 (NASA-TM-X-74335 / NOAA-S/T 76-1562) ideal gas law and Sutherland's law: {URL_US_STD_ATMOS_1976}"
        ),
        LICENSE_US_GOV_1976,
        cond,
        None,
        t_range,
        "Published U.S. Standard Atmosphere 1976 model equations",
        MaterialRank::Standard,
    );
    let nominal = ValidRange::new(293.15, 293.15, "K");
    let p_est = est_prov(cond, nominal.as_array());
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let rho_293 = air_density_1976(293.15);
    let mu_293 = air_dynamic_viscosity_1976(293.15);
    let nu_293 = mu_293 / rho_293;

    let temps = [223.15, 273.15, 288.15, 293.15, 373.15, 473.15];
    let rho_pts = sample_points(&temps, air_density_1976);
    let nu_pts = sample_points(&temps, |t| {
        air_dynamic_viscosity_1976(t) / air_density_1976(t)
    });

    let mut properties = BTreeMap::new();
    properties.insert(
        "density_kg_m3".into(),
        val(rho_293, "kg/m^3", false, tr.clone(), p_1976.clone()),
    );
    properties.insert(
        "kinematic_viscosity_m2_s".into(),
        val(nu_293, "m^2/s", false, tr.clone(), p_1976.clone()),
    );
    properties.insert(
        "dynamic_viscosity_pa_s".into(),
        val(mu_293, "Pa*s", false, tr, p_1976.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(0.0257, "W/(m*K)", false, nominal.clone(), p_est.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(1005.0, "J/(kg*K)", false, nominal.clone(), p_est),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(
            1.0 / 293.15,
            "1/K",
            false,
            nominal.clone(),
            ValueProvenance {
                temperature_range_k: nominal,
                ..p_1976.clone()
            },
        ),
    );

    let curves = vec![
        curve(
            "density_vs_temperature",
            "temperature",
            "K",
            "density",
            "kg/m^3",
            &rho_pts,
            None,
            p_1976.clone(),
        ),
        curve(
            "kinematic_viscosity_vs_temperature",
            "temperature",
            "K",
            "kinematic_viscosity",
            "m^2/s",
            &nu_pts,
            None,
            p_1976,
        ),
    ];

    MaterialRecord {
        id: "air-dry-std".into(),
        name: "Dry Air (1 atm)".into(),
        kind: MaterialKind::Fluid,
        default_condition: cond.into(),
        source_summary: format!(
            "Density and viscosity computed from U.S. Standard Atmosphere, 1976 ({URL_US_STD_ATMOS_1976}); k and cp are unverified typical estimates"
        ),
        license: LICENSE_US_GOV_1976.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves,
    }
}

fn cfrp_ud_estimate() -> MaterialRecord {
    let cond = "Unidirectional carbon/epoxy laminate, typical estimate";
    let t_range = [253.15, 393.15];
    let p_est = est_prov(cond, t_range);
    let tr = ValidRange::new(t_range[0], t_range[1], "K");
    let mut properties = BTreeMap::new();
    for (k, v, u) in [
        ("e1_pa", 1.4e11, "Pa"),
        ("e2_pa", 1.0e10, "Pa"),
        ("e3_pa", 1.0e10, "Pa"),
        ("nu12", 0.30, "1"),
        ("nu13", 0.30, "1"),
        ("nu23", 0.40, "1"),
        ("g12_pa", 5.0e9, "Pa"),
        ("g13_pa", 5.0e9, "Pa"),
        ("g23_pa", 3.5e9, "Pa"),
        ("density_kg_m3", 1580.0, "kg/m^3"),
    ] {
        properties.insert(k.into(), val(v, u, false, tr.clone(), p_est.clone()));
    }
    MaterialRecord {
        id: "cfrp-ud-estimate".into(),
        name: "CFRP Unidirectional (Orthotropic Estimate)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: ESTIMATE_SOURCE.into(),
        license: LICENSE_ESTIMATE_ONLY.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves: Vec::new(),
    }
}

fn elastomer_neohooke_estimate() -> MaterialRecord {
    let cond = "Natural rubber elastomer (~60 Shore A), Neo-Hooke typical estimate";
    let t_range = [253.15, 353.15];
    let p_est = est_prov(cond, t_range);
    let tr = ValidRange::new(t_range[0], t_range[1], "K");
    let mut properties = BTreeMap::new();
    for (k, v, u) in [
        ("c10_pa", 5.0e5, "Pa"),
        ("d1_per_pa", 2.0e-8, "1/Pa"),
        ("density_kg_m3", 1100.0, "kg/m^3"),
    ] {
        properties.insert(k.into(), val(v, u, false, tr.clone(), p_est.clone()));
    }
    MaterialRecord {
        id: "elastomer-neohooke-estimate".into(),
        name: "Elastomer 60A (Neo-Hooke Estimate)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: ESTIMATE_SOURCE.into(),
        license: LICENSE_ESTIMATE_ONLY.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves: Vec::new(),
    }
}

fn polymer_foam_estimate() -> MaterialRecord {
    let cond = "Closed-cell polyurethane foam, Hyperfoam N=1 typical estimate";
    let t_range = [253.15, 343.15];
    let p_est = est_prov(cond, t_range);
    let tr = ValidRange::new(t_range[0], t_range[1], "K");
    let mut properties = BTreeMap::new();
    for (k, v, u) in [
        ("hyperfoam_mu1_pa", 5.0e5, "Pa"),
        ("hyperfoam_alpha1", 2.0, "1"),
        ("hyperfoam_beta1", 0.25, "1"),
        ("density_kg_m3", 80.0, "kg/m^3"),
    ] {
        properties.insert(k.into(), val(v, u, false, tr.clone(), p_est.clone()));
    }
    MaterialRecord {
        id: "polymer-foam-estimate".into(),
        name: "Polymer Foam (Hyperfoam Estimate)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: ESTIMATE_SOURCE.into(),
        license: LICENSE_ESTIMATE_ONLY.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves: Vec::new(),
    }
}

fn ni_alloy_creep_estimate() -> MaterialRecord {
    let cond = "Nickel-base high-temperature alloy, Norton creep typical estimate";
    let t_range = [773.15, 1073.15];
    let p_est = est_prov(cond, t_range);
    let tr = ValidRange::new(t_range[0], t_range[1], "K");
    let mut properties = BTreeMap::new();
    for (k, v, u) in [
        ("young_modulus_pa", 1.7e11, "Pa"),
        ("poisson_ratio", 0.31, "1"),
        ("density_kg_m3", 8190.0, "kg/m^3"),
        ("creep_norton_a", 1.0e-29, "Pa^-n/s"),
        ("creep_norton_n", 3.0, "1"),
        ("creep_norton_m", 0.0, "1"),
    ] {
        properties.insert(k.into(), val(v, u, false, tr.clone(), p_est.clone()));
    }
    MaterialRecord {
        id: "ni-alloy-creep-estimate".into(),
        name: "Nickel Alloy (Norton Creep Estimate)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: ESTIMATE_SOURCE.into(),
        license: LICENSE_ESTIMATE_ONLY.into(),
        rank: MaterialRank::Estimate,
        properties,
        curves: Vec::new(),
    }
}
