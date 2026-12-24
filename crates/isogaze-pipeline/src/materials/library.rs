use super::{
    CurvePoint, MaterialKind, MaterialRank, MaterialRecord, MaterialValue, PropertyCurve,
    ValidRange, ValueProvenance,
};
use std::collections::BTreeMap;

const PUBLIC_DOMAIN_US_GOV: &str = "Public Domain (U.S. Government work, 17 U.S.C. 105)";

fn prov(
    source: &str,
    condition: &str,
    thickness_m: Option<[f64; 2]>,
    temp_k: [f64; 2],
    scatter: &str,
    rank: MaterialRank,
) -> ValueProvenance {
    ValueProvenance {
        source: source.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        condition: condition.into(),
        thickness_range_m: thickness_m.map(|[a, b]| ValidRange::new(a, b, "m")),
        temperature_range_k: ValidRange::new(temp_k[0], temp_k[1], "K"),
        scatter: scatter.into(),
        rank,
    }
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
        water_liquid(),
        air_dry_std(),
    ]
}

pub fn find_builtin(id: &str) -> Option<MaterialRecord> {
    builtin_library().into_iter().find(|m| m.id == id)
}

fn al_6061_t6() -> MaterialRecord {
    let src = "MIL-HDBK-5J (2003), Table 3.6.2.0(b1) & Figs. 3.6.2.1.1(a), 3.6.2.1.4(a), U.S. DoD";
    let cond = "T6 temper, bare sheet and plate";
    let t_range = [294.0, 477.0];
    let th_range = Some([0.00025, 0.00635]);
    let p_typical = prov(
        src,
        cond,
        th_range,
        t_range,
        "Typical nominal",
        MaterialRank::Standard,
    );
    let p_a_basis = prov(
        src,
        cond,
        th_range,
        t_range,
        "A-basis lower bound (99% population, 95% confidence)",
        MaterialRank::Standard,
    );
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(68.9e9, "Pa", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.33, "1", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(2700.0, "kg/m^3", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(241.0e6, "Pa", true, tr.clone(), p_a_basis.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(290.0e6, "Pa", true, tr.clone(), p_a_basis.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(167.0, "W/(m*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(896.0, "J/(kg*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(23.6e-6, "1/K", false, tr, p_typical.clone()),
    );

    let curves = vec![
        curve(
            "young_modulus_vs_temperature",
            "temperature",
            "K",
            "young_modulus",
            "Pa",
            &[
                (294.0, 68.9e9),
                (366.0, 66.1e9),
                (422.0, 62.7e9),
                (477.0, 57.9e9),
            ],
            Some("Piecewise linear from MIL-HDBK-5J Fig. 3.6.2.1.4(a)"),
            p_typical.clone(),
        ),
        curve(
            "yield_strength_vs_temperature",
            "temperature",
            "K",
            "yield_strength",
            "Pa",
            &[
                (294.0, 241.0e6),
                (366.0, 224.0e6),
                (422.0, 198.0e6),
                (477.0, 152.0e6),
            ],
            Some("A-basis scaled by MIL-HDBK-5J Fig. 3.6.2.1.1(a)"),
            p_a_basis.clone(),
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
            Some("Lower-bound isotropic hardening curve anchored to A-basis yield"),
            p_a_basis,
        ),
    ];

    MaterialRecord {
        id: "al-6061-t6".into(),
        name: "Aluminum 6061-T6".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: src.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        rank: MaterialRank::Standard,
        properties,
        curves,
    }
}

fn al_7075_t6() -> MaterialRecord {
    let src = "MIL-HDBK-5J (2003), Table 3.7.4.0(b) & Figs. 3.7.4.1.1(a), 3.7.4.1.4(a), U.S. DoD";
    let cond = "T6 temper, bare sheet and plate";
    let t_range = [294.0, 422.0];
    let th_range = Some([0.0010, 0.00635]);
    let p_typical = prov(
        src,
        cond,
        th_range,
        t_range,
        "Typical nominal",
        MaterialRank::Standard,
    );
    let p_a_basis = prov(
        src,
        cond,
        th_range,
        t_range,
        "A-basis lower bound (99% population, 95% confidence)",
        MaterialRank::Standard,
    );
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(71.7e9, "Pa", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.33, "1", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(2810.0, "kg/m^3", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(455.0e6, "Pa", true, tr.clone(), p_a_basis.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(524.0e6, "Pa", true, tr.clone(), p_a_basis.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(130.0, "W/(m*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(960.0, "J/(kg*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(23.4e-6, "1/K", false, tr, p_typical.clone()),
    );

    let curves = vec![
        curve(
            "young_modulus_vs_temperature",
            "temperature",
            "K",
            "young_modulus",
            "Pa",
            &[(294.0, 71.7e9), (366.0, 68.1e9), (422.0, 63.8e9)],
            Some("Piecewise linear from MIL-HDBK-5J Fig. 3.7.4.1.4(a)"),
            p_typical,
        ),
        curve(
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
            Some("Lower-bound isotropic hardening curve anchored to A-basis yield"),
            p_a_basis,
        ),
    ];

    MaterialRecord {
        id: "al-7075-t6".into(),
        name: "Aluminum 7075-T6".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: src.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        rank: MaterialRank::Standard,
        properties,
        curves,
    }
}

fn steel_4130_norm() -> MaterialRecord {
    let src = "MIL-HDBK-5J (2003), Table 2.3.1.0(b1), U.S. DoD";
    let cond = "Normalized sheet and plate";
    let t_range = [294.0, 644.0];
    let th_range = Some([0.0005, 0.00635]);
    let p_typical = prov(
        src,
        cond,
        th_range,
        t_range,
        "Typical nominal",
        MaterialRank::Standard,
    );
    let p_s_basis = prov(
        src,
        cond,
        th_range,
        t_range,
        "S-basis specification minimum",
        MaterialRank::Standard,
    );
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(200.0e9, "Pa", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.29, "1", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(7850.0, "kg/m^3", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(483.0e6, "Pa", true, tr.clone(), p_s_basis.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(621.0e6, "Pa", true, tr.clone(), p_s_basis.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(42.7, "W/(m*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(477.0, "J/(kg*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(11.3e-6, "1/K", false, tr, p_typical.clone()),
    );

    let curves = vec![
        curve(
            "young_modulus_vs_temperature",
            "temperature",
            "K",
            "young_modulus",
            "Pa",
            &[
                (294.0, 200.0e9),
                (477.0, 188.0e9),
                (589.0, 178.0e9),
                (644.0, 172.0e9),
            ],
            Some("Piecewise linear from MIL-HDBK-5J Ch. 2"),
            p_typical,
        ),
        curve(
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
            Some("Lower-bound isotropic hardening curve anchored to S-basis yield"),
            p_s_basis,
        ),
    ];

    MaterialRecord {
        id: "steel-4130-norm".into(),
        name: "AISI 4130 Steel (Normalized)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: src.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        rank: MaterialRank::Standard,
        properties,
        curves,
    }
}

fn steel_a36() -> MaterialRecord {
    let src = "FHWA-NHI-15-044 / NIST Technical Note 1907 (U.S. Government public domain)";
    let cond = "Hot-rolled structural carbon steel plate";
    let t_range = [293.15, 673.15];
    let th_range = Some([0.003, 0.200]);
    let p_typical = prov(
        src,
        cond,
        th_range,
        t_range,
        "Typical nominal",
        MaterialRank::Standard,
    );
    let p_min = prov(
        src,
        cond,
        th_range,
        t_range,
        "Specification minimum lower bound",
        MaterialRank::Standard,
    );
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(200.0e9, "Pa", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.30, "1", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(7850.0, "kg/m^3", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(250.0e6, "Pa", true, tr.clone(), p_min.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(400.0e6, "Pa", true, tr.clone(), p_min.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(50.0, "W/(m*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(490.0, "J/(kg*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(12.0e-6, "1/K", false, tr, p_typical.clone()),
    );

    let curves = vec![
        curve(
            "young_modulus_vs_temperature",
            "temperature",
            "K",
            "young_modulus",
            "Pa",
            &[
                (293.15, 200.0e9),
                (473.15, 180.0e9),
                (573.15, 160.0e9),
                (673.15, 140.0e9),
            ],
            Some("NIST elevated-temperature structural steel reduction factors"),
            p_typical,
        ),
        curve(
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
            Some("Lower-bound elastic-plastic curve anchored to 250 MPa minimum yield"),
            p_min,
        ),
    ];

    MaterialRecord {
        id: "steel-a36".into(),
        name: "Structural Steel A36".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: src.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        rank: MaterialRank::Standard,
        properties,
        curves,
    }
}

fn ss_304_annealed() -> MaterialRecord {
    let src = "NIST Cryogenic Material Properties Database & MIL-HDBK-5J Ch. 2, U.S. Government";
    let cond = "Annealed austenitic stainless steel sheet/plate";
    let t_range = [77.0, 573.0];
    let th_range = Some([0.0005, 0.050]);
    let p_typical = prov(
        src,
        cond,
        th_range,
        t_range,
        "Typical nominal",
        MaterialRank::Standard,
    );
    let p_min = prov(
        src,
        cond,
        th_range,
        t_range,
        "Specification minimum lower bound",
        MaterialRank::Standard,
    );
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(193.0e9, "Pa", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.29, "1", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(8000.0, "kg/m^3", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(205.0e6, "Pa", true, tr.clone(), p_min.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(515.0e6, "Pa", true, tr.clone(), p_min.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(16.2, "W/(m*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(500.0, "J/(kg*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(17.2e-6, "1/K", false, tr, p_typical.clone()),
    );

    let curves = vec![
        curve(
            "young_modulus_vs_temperature",
            "temperature",
            "K",
            "young_modulus",
            "Pa",
            &[
                (77.0, 209.0e9),
                (200.0, 201.0e9),
                (293.0, 193.0e9),
                (473.0, 179.0e9),
                (573.0, 171.0e9),
            ],
            Some("NIST Cryogenic & elevated-temperature curve fit (<= 2% residual)"),
            p_typical,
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
            Some("Lower-bound isotropic hardening curve anchored to 205 MPa minimum yield"),
            p_min,
        ),
    ];

    MaterialRecord {
        id: "ss-304-annealed".into(),
        name: "AISI 304 Stainless Steel (Annealed)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: src.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        rank: MaterialRank::Standard,
        properties,
        curves,
    }
}

fn ti_6al_4v_annealed() -> MaterialRecord {
    let src = "MIL-HDBK-5J (2003), Table 5.4.1.0(b), U.S. DoD";
    let cond = "Annealed sheet and plate";
    let t_range = [294.0, 589.0];
    let th_range = Some([0.0005, 0.00475]);
    let p_typical = prov(
        src,
        cond,
        th_range,
        t_range,
        "Typical nominal",
        MaterialRank::Standard,
    );
    let p_a_basis = prov(
        src,
        cond,
        th_range,
        t_range,
        "A-basis lower bound (99% population, 95% confidence)",
        MaterialRank::Standard,
    );
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        val(110.3e9, "Pa", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "poisson_ratio".into(),
        val(0.31, "1", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "density_kg_m3".into(),
        val(4430.0, "kg/m^3", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "yield_strength_pa".into(),
        val(827.0e6, "Pa", true, tr.clone(), p_a_basis.clone()),
    );
    properties.insert(
        "ultimate_strength_pa".into(),
        val(896.0e6, "Pa", true, tr.clone(), p_a_basis.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(6.7, "W/(m*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(526.0, "J/(kg*K)", false, tr.clone(), p_typical.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(8.6e-6, "1/K", false, tr, p_typical.clone()),
    );

    let curves = vec![
        curve(
            "young_modulus_vs_temperature",
            "temperature",
            "K",
            "young_modulus",
            "Pa",
            &[
                (294.0, 110.3e9),
                (422.0, 102.6e9),
                (533.0, 96.0e9),
                (589.0, 92.7e9),
            ],
            Some("Piecewise linear from MIL-HDBK-5J Fig. 5.4.1.1.4"),
            p_typical,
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
            Some("Lower-bound isotropic hardening curve anchored to A-basis yield"),
            p_a_basis,
        ),
    ];

    MaterialRecord {
        id: "ti-6al-4v-annealed".into(),
        name: "Ti-6Al-4V (Annealed)".into(),
        kind: MaterialKind::Solid,
        default_condition: cond.into(),
        source_summary: src.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        rank: MaterialRank::Standard,
        properties,
        curves,
    }
}

fn water_liquid() -> MaterialRecord {
    let src = "NIST Chemistry WebBook (IAPWS-95 reference tables at 101.325 kPa), U.S. Government";
    let cond = "Pure liquid water at 101.325 kPa, nominal 293.15 K";
    let t_range = [278.15, 368.15];
    let p_ref = prov(
        src,
        cond,
        None,
        t_range,
        "Reference standard (<= 0.1% uncertainty)",
        MaterialRank::Standard,
    );
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "density_kg_m3".into(),
        val(998.2, "kg/m^3", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "kinematic_viscosity_m2_s".into(),
        val(1.004e-6, "m^2/s", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "dynamic_viscosity_pa_s".into(),
        val(1.002e-3, "Pa*s", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(0.598, "W/(m*K)", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(4184.0, "J/(kg*K)", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(2.07e-4, "1/K", false, tr, p_ref.clone()),
    );

    let curves = vec![
        curve(
            "density_vs_temperature",
            "temperature",
            "K",
            "density",
            "kg/m^3",
            &[
                (278.15, 999.97),
                (293.15, 998.21),
                (313.15, 992.22),
                (333.15, 983.20),
                (353.15, 971.79),
                (368.15, 961.89),
            ],
            Some("IAPWS-95 tabulated points at 101.325 kPa"),
            p_ref.clone(),
        ),
        curve(
            "kinematic_viscosity_vs_temperature",
            "temperature",
            "K",
            "kinematic_viscosity",
            "m^2/s",
            &[
                (278.15, 1.519e-6),
                (293.15, 1.004e-6),
                (313.15, 6.580e-7),
                (333.15, 4.745e-7),
                (353.15, 3.648e-7),
                (368.15, 3.095e-7),
            ],
            Some("IAPWS-95 tabulated points at 101.325 kPa"),
            p_ref,
        ),
    ];

    MaterialRecord {
        id: "water-liquid".into(),
        name: "Water (Liquid, 1 atm)".into(),
        kind: MaterialKind::Fluid,
        default_condition: cond.into(),
        source_summary: src.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        rank: MaterialRank::Standard,
        properties,
        curves,
    }
}

fn air_dry_std() -> MaterialRecord {
    let src = "U.S. Standard Atmosphere (1976, NOAA-S/T 76-1562) & NIST Reference Fluid Tables";
    let cond = "Dry air at 101.325 kPa, nominal 293.15 K";
    let t_range = [223.15, 473.15];
    let p_ref = prov(
        src,
        cond,
        None,
        t_range,
        "Reference standard (<= 0.5% uncertainty)",
        MaterialRank::Standard,
    );
    let tr = ValidRange::new(t_range[0], t_range[1], "K");

    let mut properties = BTreeMap::new();
    properties.insert(
        "density_kg_m3".into(),
        val(1.204, "kg/m^3", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "kinematic_viscosity_m2_s".into(),
        val(1.511e-5, "m^2/s", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "dynamic_viscosity_pa_s".into(),
        val(1.820e-5, "Pa*s", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "thermal_conductivity_w_mk".into(),
        val(0.0257, "W/(m*K)", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "specific_heat_j_kgk".into(),
        val(1005.0, "J/(kg*K)", false, tr.clone(), p_ref.clone()),
    );
    properties.insert(
        "thermal_expansion_1_k".into(),
        val(3.41e-3, "1/K", false, tr, p_ref.clone()),
    );

    let curves = vec![
        curve(
            "density_vs_temperature",
            "temperature",
            "K",
            "density",
            "kg/m^3",
            &[
                (223.15, 1.582),
                (273.15, 1.292),
                (293.15, 1.204),
                (373.15, 0.946),
                (473.15, 0.746),
            ],
            Some("Ideal gas at 101.325 kPa"),
            p_ref.clone(),
        ),
        curve(
            "kinematic_viscosity_vs_temperature",
            "temperature",
            "K",
            "kinematic_viscosity",
            "m^2/s",
            &[
                (223.15, 9.21e-6),
                (273.15, 1.330e-5),
                (293.15, 1.511e-5),
                (373.15, 2.306e-5),
                (473.15, 3.463e-5),
            ],
            Some("Sutherland viscosity / ideal-gas density at 101.325 kPa"),
            p_ref,
        ),
    ];

    MaterialRecord {
        id: "air-dry-std".into(),
        name: "Dry Air (1 atm)".into(),
        kind: MaterialKind::Fluid,
        default_condition: cond.into(),
        source_summary: src.into(),
        license: PUBLIC_DOMAIN_US_GOV.into(),
        rank: MaterialRank::Standard,
        properties,
        curves,
    }
}
