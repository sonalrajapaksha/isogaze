use super::{
    HandCalcError, HandCalcResult, build_result, range_check, require_nonnegative, require_poisson,
    require_positive, step,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BeamSupport {
    CantileverPointEnd,
    CantileverUniform,
    SimplySupportedCenter,
    SimplySupportedUniform,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BeamInput {
    pub support: BeamSupport,
    pub length_m: f64,
    pub width_m: f64,
    pub height_m: f64,
    pub young_modulus_pa: f64,
    pub total_load_n: f64,
    #[serde(default)]
    pub density_kg_m3: Option<f64>,
}

pub fn beam(input: &BeamInput) -> Result<HandCalcResult, HandCalcError> {
    let l = require_positive("length_m", input.length_m)?;
    let b = require_positive("width_m", input.width_m)?;
    let h = require_positive("height_m", input.height_m)?;
    let e = require_positive("young_modulus_pa", input.young_modulus_pa)?;
    let f = require_positive("total_load_n", input.total_load_n)?;
    let inertia = b * h.powi(3) / 12.0;
    let section_modulus = b * h.powi(2) / 6.0;
    let (deflection, moment, lambda1, case_name) = match input.support {
        BeamSupport::CantileverPointEnd => (
            f * l.powi(3) / (3.0 * e * inertia),
            f * l,
            1.87510407,
            "cantilever beam with tip point load",
        ),
        BeamSupport::CantileverUniform => (
            f * l.powi(3) / (8.0 * e * inertia),
            f * l / 2.0,
            1.87510407,
            "cantilever beam with uniform load",
        ),
        BeamSupport::SimplySupportedCenter => (
            f * l.powi(3) / (48.0 * e * inertia),
            f * l / 4.0,
            PI,
            "simply supported beam with center load",
        ),
        BeamSupport::SimplySupportedUniform => (
            5.0 * f * l.powi(3) / (384.0 * e * inertia),
            f * l / 8.0,
            PI,
            "simply supported beam with uniform load",
        ),
    };
    let bending_stress = moment / section_modulus;
    let slenderness = l / h;
    let deflection_ratio = deflection / l;
    let mut steps = vec![
        step("Second moment of area", "I = b * h^3 / 12", inertia, "m^4"),
        step("Section modulus", "S = b * h^2 / 6", section_modulus, "m^3"),
        step("Maximum bending moment", "M_max", moment, "N*m"),
        step("Maximum deflection", "delta_max", deflection, "m"),
        step(
            "Maximum bending stress",
            "sigma_max = M_max / S",
            bending_stress,
            "Pa",
        ),
    ];
    let mut outputs = vec![
        ("max_deflection_m", deflection, "m"),
        ("max_bending_stress_pa", bending_stress, "Pa"),
        ("max_moment_n_m", moment, "N*m"),
        ("second_moment_m4", inertia, "m^4"),
    ];
    if let Some(rho) = input.density_kg_m3 {
        let rho = require_positive("density_kg_m3", rho)?;
        let area = b * h;
        let f1 = (lambda1 * lambda1 / (2.0 * PI * l * l)) * (e * inertia / (rho * area)).sqrt();
        steps.push(step(
            "First bending natural frequency",
            "f1 = (lambda1^2 / (2*pi*L^2)) * sqrt(E*I / (rho*A))",
            f1,
            "Hz",
        ));
        outputs.push(("first_natural_frequency_hz", f1, "Hz"));
    }
    let valid_range = vec![
        range_check(
            "slenderness L/h",
            slenderness,
            "L/h >= 10 for Euler-Bernoulli theory",
            slenderness >= 10.0,
        ),
        range_check(
            "deflection ratio delta/L",
            deflection_ratio,
            "delta/L <= 0.05 for small-deflection theory",
            deflection_ratio <= 0.05,
        ),
    ];
    Ok(build_result(
        "beam",
        case_name,
        deflection,
        "m",
        outputs,
        steps,
        "Euler-Bernoulli beam theory (Timoshenko & Gere, Mechanics of Materials)",
        valid_range,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlateGeometry {
    CircularClamped,
    CircularSimplySupported,
    SquareClamped,
    SquareSimplySupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlateInput {
    pub geometry: PlateGeometry,
    pub span_or_radius_m: f64,
    pub thickness_m: f64,
    pub pressure_pa: f64,
    pub young_modulus_pa: f64,
    pub poisson_ratio: f64,
}

pub fn plate(input: &PlateInput) -> Result<HandCalcResult, HandCalcError> {
    let a = require_positive("span_or_radius_m", input.span_or_radius_m)?;
    let t = require_positive("thickness_m", input.thickness_m)?;
    let p = require_positive("pressure_pa", input.pressure_pa)?;
    let e = require_positive("young_modulus_pa", input.young_modulus_pa)?;
    let nu = require_poisson("poisson_ratio", input.poisson_ratio)?;
    let d = e * t.powi(3) / (12.0 * (1.0 - nu * nu));
    let (w_max, sigma_max, case_name) = match input.geometry {
        PlateGeometry::CircularClamped => (
            p * a.powi(4) / (64.0 * d),
            0.75 * p * (a / t).powi(2),
            "clamped circular plate under uniform pressure",
        ),
        PlateGeometry::CircularSimplySupported => (
            (5.0 + nu) * p * a.powi(4) / (64.0 * (1.0 + nu) * d),
            (3.0 * (3.0 + nu) / 8.0) * p * (a / t).powi(2),
            "simply supported circular plate under uniform pressure",
        ),
        PlateGeometry::SquareClamped => (
            0.00126 * p * a.powi(4) / d,
            0.3078 * p * (a / t).powi(2),
            "clamped square plate under uniform pressure",
        ),
        PlateGeometry::SquareSimplySupported => (
            0.00406 * p * a.powi(4) / d,
            0.2874 * p * (a / t).powi(2),
            "simply supported square plate under uniform pressure",
        ),
    };
    let span_thickness = a / t;
    let defl_thickness = w_max / t;
    let steps = vec![
        step(
            "Flexural rigidity",
            "D = E * t^3 / (12 * (1 - nu^2))",
            d,
            "N*m",
        ),
        step("Center deflection", "w_max", w_max, "m"),
        step("Maximum bending stress", "sigma_max", sigma_max, "Pa"),
    ];
    let valid_range = vec![
        range_check(
            "span-to-thickness ratio",
            span_thickness,
            "a/t >= 10 for Kirchhoff thin-plate theory",
            span_thickness >= 10.0,
        ),
        range_check(
            "deflection-to-thickness ratio",
            defl_thickness,
            "w_max/t <= 0.5 for linear membrane-free bending",
            defl_thickness <= 0.5,
        ),
    ];
    Ok(build_result(
        "plate",
        case_name,
        w_max,
        "m",
        vec![
            ("max_deflection_m", w_max, "m"),
            ("max_bending_stress_pa", sigma_max, "Pa"),
            ("flexural_rigidity_n_m", d, "N*m"),
        ],
        steps,
        "Kirchhoff-Love thin plate theory (Timoshenko & Woinowsky-Krieger, Theory of Plates and Shells)",
        valid_range,
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoltInput {
    pub tensile_stress_area_m2: f64,
    pub preload_n: f64,
    pub external_axial_load_n: f64,
    pub external_shear_load_n: f64,
    pub bolt_stiffness_n_m: f64,
    pub member_stiffness_n_m: f64,
    pub proof_strength_pa: f64,
}

pub fn bolt(input: &BoltInput) -> Result<HandCalcResult, HandCalcError> {
    let area = require_positive("tensile_stress_area_m2", input.tensile_stress_area_m2)?;
    let fi = require_nonnegative("preload_n", input.preload_n)?;
    let p_ax = require_nonnegative("external_axial_load_n", input.external_axial_load_n)?;
    let p_sh = require_nonnegative("external_shear_load_n", input.external_shear_load_n)?;
    let kb = require_positive("bolt_stiffness_n_m", input.bolt_stiffness_n_m)?;
    let km = require_positive("member_stiffness_n_m", input.member_stiffness_n_m)?;
    let sp = require_positive("proof_strength_pa", input.proof_strength_pa)?;
    let c = kb / (kb + km);
    let fb = fi + c * p_ax;
    let fm = fi - (1.0 - c) * p_ax;
    let sigma_axial = fb / area;
    let tau_shear = p_sh / area;
    let sigma_vm = (sigma_axial.powi(2) + 3.0 * tau_shear.powi(2)).sqrt();
    let safety_factor = sp / sigma_vm.max(1e-30);
    let preload_ratio = (fi / area) / sp;
    let steps = vec![
        step("Joint stiffness factor", "C = k_b / (k_b + k_m)", c, "1"),
        step("Resultant bolt tension", "F_b = F_i + C * P_axial", fb, "N"),
        step(
            "Remaining clamp force",
            "F_m = F_i - (1 - C) * P_axial",
            fm,
            "N",
        ),
        step("Bolt axial stress", "sigma = F_b / A_t", sigma_axial, "Pa"),
        step("Bolt shear stress", "tau = P_shear / A_t", tau_shear, "Pa"),
        step(
            "Combined von Mises stress",
            "sigma_vm = sqrt(sigma^2 + 3 * tau^2)",
            sigma_vm,
            "Pa",
        ),
        step(
            "Proof-load safety factor",
            "n_p = S_p / sigma_vm",
            safety_factor,
            "1",
        ),
    ];
    let valid_range = vec![
        range_check(
            "remaining clamp force F_m",
            fm,
            "F_m > 0 (joint must not separate)",
            fm > 0.0,
        ),
        range_check(
            "preload ratio sigma_i/S_p",
            preload_ratio,
            "0.5 <= sigma_i/S_p <= 0.9 for standard preloaded bolts",
            (0.5..=0.9).contains(&preload_ratio),
        ),
    ];
    Ok(build_result(
        "bolt",
        "preloaded bolted joint under axial and shear load",
        sigma_vm,
        "Pa",
        vec![
            ("von_mises_stress_pa", sigma_vm, "Pa"),
            ("bolt_tension_n", fb, "N"),
            ("clamp_force_n", fm, "N"),
            ("joint_stiffness_factor", c, "1"),
            ("proof_safety_factor", safety_factor, "1"),
        ],
        steps,
        "Linear bolted-joint stiffness model (Budynas & Nisbett, Shigley's Mechanical Engineering Design)",
        valid_range,
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WeldInput {
    pub leg_size_m: f64,
    pub total_length_m: f64,
    pub shear_force_n: f64,
    pub bending_moment_n_m: f64,
    pub section_modulus_m3: f64,
}

pub fn weld(input: &WeldInput) -> Result<HandCalcResult, HandCalcError> {
    let leg = require_positive("leg_size_m", input.leg_size_m)?;
    let length = require_positive("total_length_m", input.total_length_m)?;
    let force = require_nonnegative("shear_force_n", input.shear_force_n)?;
    let moment = require_nonnegative("bending_moment_n_m", input.bending_moment_n_m)?;
    let z = require_positive("section_modulus_m3", input.section_modulus_m3)?;
    let throat = std::f64::consts::FRAC_1_SQRT_2 * leg;
    let area = throat * length;
    let tau_direct = force / area;
    let sigma_bend = moment / z;
    let tau_combined = tau_direct.hypot(sigma_bend);
    let length_to_leg = length / leg;
    let steps = vec![
        step("Effective throat thickness", "a = 0.7071 * h", throat, "m"),
        step("Throat area", "A_w = a * L", area, "m^2"),
        step("Direct throat shear", "tau_d = F / A_w", tau_direct, "Pa"),
        step(
            "Bending throat stress",
            "sigma_b = M / Z_w",
            sigma_bend,
            "Pa",
        ),
        step(
            "Combined throat stress",
            "tau_c = sqrt(tau_d^2 + sigma_b^2)",
            tau_combined,
            "Pa",
        ),
    ];
    let valid_range = vec![range_check(
        "weld length to leg ratio L/h",
        length_to_leg,
        "L/h >= 4 for effective fillet weld",
        length_to_leg >= 4.0,
    )];
    Ok(build_result(
        "weld",
        "fillet weld throat stress",
        tau_combined,
        "Pa",
        vec![
            ("combined_throat_stress_pa", tau_combined, "Pa"),
            ("throat_thickness_m", throat, "m"),
            ("throat_area_m2", area, "m^2"),
            ("direct_shear_pa", tau_direct, "Pa"),
            ("bending_stress_pa", sigma_bend, "Pa"),
        ],
        steps,
        "Classical fillet-weld throat mechanics (Budynas & Nisbett, Shigley's Mechanical Engineering Design)",
        valid_range,
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShaftInput {
    pub outer_diameter_m: f64,
    #[serde(default)]
    pub inner_diameter_m: f64,
    pub length_m: f64,
    pub torque_n_m: f64,
    pub bending_moment_n_m: f64,
    pub young_modulus_pa: f64,
    pub poisson_ratio: f64,
    #[serde(default)]
    pub density_kg_m3: Option<f64>,
}

pub fn shaft(input: &ShaftInput) -> Result<HandCalcResult, HandCalcError> {
    let d_o = require_positive("outer_diameter_m", input.outer_diameter_m)?;
    let d_i = require_nonnegative("inner_diameter_m", input.inner_diameter_m)?;
    if d_i >= d_o {
        return Err(HandCalcError::InvalidInput {
            field: "inner_diameter_m",
            requirement: "less than outer_diameter_m",
            value: d_i,
        });
    }
    let l = require_positive("length_m", input.length_m)?;
    let t = require_nonnegative("torque_n_m", input.torque_n_m)?;
    let m = require_nonnegative("bending_moment_n_m", input.bending_moment_n_m)?;
    let e = require_positive("young_modulus_pa", input.young_modulus_pa)?;
    let nu = require_poisson("poisson_ratio", input.poisson_ratio)?;
    let g = e / (2.0 * (1.0 + nu));
    let j = PI * (d_o.powi(4) - d_i.powi(4)) / 32.0;
    let i = j / 2.0;
    let c = d_o / 2.0;
    let tau = t * c / j;
    let sigma = m * c / i;
    let vm = (sigma.powi(2) + 3.0 * tau.powi(2)).sqrt();
    let twist_rad = t * l / (g * j);
    let mut steps = vec![
        step("Shear modulus", "G = E / (2 * (1 + nu))", g, "Pa"),
        step(
            "Polar moment of inertia",
            "J = pi * (d_o^4 - d_i^4) / 32",
            j,
            "m^4",
        ),
        step("Torsional shear stress", "tau = T * c / J", tau, "Pa"),
        step("Bending stress", "sigma = M * c / I", sigma, "Pa"),
        step(
            "Von Mises stress",
            "sigma_vm = sqrt(sigma^2 + 3 * tau^2)",
            vm,
            "Pa",
        ),
        step(
            "Angle of twist",
            "theta = T * L / (G * J)",
            twist_rad,
            "rad",
        ),
    ];
    let mut outputs = vec![
        ("von_mises_stress_pa", vm, "Pa"),
        ("torsional_shear_pa", tau, "Pa"),
        ("bending_stress_pa", sigma, "Pa"),
        ("twist_angle_rad", twist_rad, "rad"),
    ];
    if let Some(rho) = input.density_kg_m3 {
        let rho = require_positive("density_kg_m3", rho)?;
        let area = PI * (d_o.powi(2) - d_i.powi(2)) / 4.0;
        let f_crit = (PI / (2.0 * l * l)) * (e * i / (rho * area)).sqrt();
        steps.push(step(
            "First simply-supported critical speed",
            "f_cr = (pi / (2*L^2)) * sqrt(E*I / (rho*A))",
            f_crit,
            "Hz",
        ));
        outputs.push(("first_critical_speed_hz", f_crit, "Hz"));
    }
    let valid_range = vec![range_check(
        "length-to-diameter ratio L/d_o",
        l / d_o,
        "L/d_o >= 4 for slender shaft bending",
        l / d_o >= 4.0,
    )];
    Ok(build_result(
        "shaft",
        "circular shaft under combined bending and torsion",
        vm,
        "Pa",
        outputs,
        steps,
        "Circular shaft mechanics (Timoshenko & Gere, Mechanics of Materials)",
        valid_range,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BearingType {
    Ball,
    Roller,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BearingInput {
    pub bearing_type: BearingType,
    pub dynamic_load_rating_n: f64,
    pub equivalent_load_n: f64,
    pub speed_rpm: f64,
}

pub fn bearing(input: &BearingInput) -> Result<HandCalcResult, HandCalcError> {
    let c = require_positive("dynamic_load_rating_n", input.dynamic_load_rating_n)?;
    let p = require_positive("equivalent_load_n", input.equivalent_load_n)?;
    let rpm = require_positive("speed_rpm", input.speed_rpm)?;
    let exponent = match input.bearing_type {
        BearingType::Ball => 3.0,
        BearingType::Roller => 10.0 / 3.0,
    };
    let l10_mrev = (c / p).powf(exponent);
    let l10_hours = l10_mrev * 1e6 / (60.0 * rpm);
    let load_ratio = p / c;
    let steps = vec![
        step(
            "Life exponent",
            "p (3 for ball, 10/3 for roller)",
            exponent,
            "1",
        ),
        step(
            "Basic rating life in million revolutions",
            "L10 = (C / P)^p",
            l10_mrev,
            "1e6 rev",
        ),
        step(
            "Basic rating life in hours",
            "L10h = L10 * 1e6 / (60 * n)",
            l10_hours,
            "h",
        ),
    ];
    let valid_range = vec![range_check(
        "load ratio P/C",
        load_ratio,
        "P/C <= 0.5 for rolling-element fatigue life law",
        load_ratio <= 0.5,
    )];
    Ok(build_result(
        "bearing",
        "rolling bearing basic rating life L10",
        l10_hours,
        "h",
        vec![
            ("l10_hours", l10_hours, "h"),
            ("l10_million_revolutions", l10_mrev, "1e6 rev"),
        ],
        steps,
        "Lundberg-Palmgren rolling-contact fatigue life relation",
        valid_range,
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpringInput {
    pub wire_diameter_m: f64,
    pub mean_coil_diameter_m: f64,
    pub active_coils: f64,
    pub shear_modulus_pa: f64,
    pub axial_load_n: f64,
}

pub fn spring(input: &SpringInput) -> Result<HandCalcResult, HandCalcError> {
    let d = require_positive("wire_diameter_m", input.wire_diameter_m)?;
    let dm = require_positive("mean_coil_diameter_m", input.mean_coil_diameter_m)?;
    let na = require_positive("active_coils", input.active_coils)?;
    let g = require_positive("shear_modulus_pa", input.shear_modulus_pa)?;
    let f = require_positive("axial_load_n", input.axial_load_n)?;
    let c = dm / d;
    if c <= 1.0 {
        return Err(HandCalcError::InvalidInput {
            field: "mean_coil_diameter_m",
            requirement: "greater than wire_diameter_m",
            value: dm,
        });
    }
    let kw = (4.0 * c - 1.0) / (4.0 * c - 4.0) + 0.615 / c;
    let rate = g * d.powi(4) / (8.0 * dm.powi(3) * na);
    let deflection = f / rate;
    let shear_stress = kw * 8.0 * f * dm / (PI * d.powi(3));
    let steps = vec![
        step("Spring index", "C = D / d", c, "1"),
        step(
            "Wahl curvature factor",
            "K_w = (4C - 1)/(4C - 4) + 0.615/C",
            kw,
            "1",
        ),
        step("Spring rate", "k = G * d^4 / (8 * D^3 * N_a)", rate, "N/m"),
        step("Axial deflection", "delta = F / k", deflection, "m"),
        step(
            "Corrected shear stress",
            "tau = K_w * 8 * F * D / (pi * d^3)",
            shear_stress,
            "Pa",
        ),
    ];
    let valid_range = vec![
        range_check(
            "spring index C",
            c,
            "4 <= C <= 12",
            (4.0..=12.0).contains(&c),
        ),
        range_check("active coils N_a", na, "N_a >= 3", na >= 3.0),
    ];
    Ok(build_result(
        "spring",
        "helical compression spring",
        shear_stress,
        "Pa",
        vec![
            ("max_shear_stress_pa", shear_stress, "Pa"),
            ("spring_rate_n_m", rate, "N/m"),
            ("deflection_m", deflection, "m"),
            ("wahl_factor", kw, "1"),
        ],
        steps,
        "Wahl helical spring equations (Wahl, Mechanical Springs)",
        valid_range,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VesselKind {
    ThinCylinder,
    ThinSphere,
    ThickCylinderLame,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PressureVesselInput {
    pub kind: VesselKind,
    pub inner_radius_m: f64,
    pub outer_radius_m: f64,
    pub internal_pressure_pa: f64,
    #[serde(default)]
    pub external_pressure_pa: f64,
}

pub fn pressure_vessel(input: &PressureVesselInput) -> Result<HandCalcResult, HandCalcError> {
    let ri = require_positive("inner_radius_m", input.inner_radius_m)?;
    let ro = require_positive("outer_radius_m", input.outer_radius_m)?;
    if ro <= ri {
        return Err(HandCalcError::InvalidInput {
            field: "outer_radius_m",
            requirement: "greater than inner_radius_m",
            value: ro,
        });
    }
    let pi = require_nonnegative("internal_pressure_pa", input.internal_pressure_pa)?;
    let po = require_nonnegative("external_pressure_pa", input.external_pressure_pa)?;
    let t = ro - ri;
    let r_over_t = ri / t;
    let (hoop, axial, radial, case_name, range_checks) = match input.kind {
        VesselKind::ThinCylinder => {
            let dp = pi - po;
            let sh = dp * ri / t;
            let sa = dp * ri / (2.0 * t);
            (
                sh,
                sa,
                -pi,
                "thin-walled cylindrical pressure vessel",
                vec![range_check(
                    "radius-to-thickness ratio r_i/t",
                    r_over_t,
                    "r_i/t >= 10 for thin-wall membrane theory",
                    r_over_t >= 10.0,
                )],
            )
        }
        VesselKind::ThinSphere => {
            let dp = pi - po;
            let sh = dp * ri / (2.0 * t);
            (
                sh,
                sh,
                -pi,
                "thin-walled spherical pressure vessel",
                vec![range_check(
                    "radius-to-thickness ratio r_i/t",
                    r_over_t,
                    "r_i/t >= 10 for thin-wall membrane theory",
                    r_over_t >= 10.0,
                )],
            )
        }
        VesselKind::ThickCylinderLame => {
            let ri2 = ri * ri;
            let ro2 = ro * ro;
            let denom = ro2 - ri2;
            let sh = (pi * ri2 - po * ro2 + (pi - po) * ro2) / denom;
            let sa = (pi * ri2 - po * ro2) / denom;
            let sr = -pi;
            (
                sh,
                sa,
                sr,
                "thick-walled cylinder (Lame equations at inner wall)",
                vec![range_check(
                    "radius ratio r_o/r_i",
                    ro / ri,
                    "r_o/r_i > 1",
                    ro > ri,
                )],
            )
        }
    };
    let vm = (0.5 * ((hoop - axial).powi(2) + (axial - radial).powi(2) + (radial - hoop).powi(2)))
        .sqrt();
    let steps = vec![
        step("Wall thickness", "t = r_o - r_i", t, "m"),
        step("Inner-wall hoop stress", "sigma_theta", hoop, "Pa"),
        step("Axial stress (closed ends)", "sigma_z", axial, "Pa"),
        step("Inner-wall radial stress", "sigma_r = -p_i", radial, "Pa"),
        step("Inner-wall von Mises stress", "sigma_vm", vm, "Pa"),
    ];
    Ok(build_result(
        "pressure_vessel",
        case_name,
        hoop,
        "Pa",
        vec![
            ("hoop_stress_pa", hoop, "Pa"),
            ("axial_stress_pa", axial, "Pa"),
            ("radial_stress_pa", radial, "Pa"),
            ("von_mises_stress_pa", vm, "Pa"),
        ],
        steps,
        "Membrane and Lame thick-cylinder elasticity (Timoshenko & Goodier, Theory of Elasticity)",
        range_checks,
    ))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ColumnInput {
    pub length_m: f64,
    pub area_m2: f64,
    pub second_moment_m4: f64,
    pub young_modulus_pa: f64,
    pub yield_strength_pa: f64,
    pub effective_length_factor_k: f64,
}

pub fn column(input: &ColumnInput) -> Result<HandCalcResult, HandCalcError> {
    let l = require_positive("length_m", input.length_m)?;
    let a = require_positive("area_m2", input.area_m2)?;
    let i = require_positive("second_moment_m4", input.second_moment_m4)?;
    let e = require_positive("young_modulus_pa", input.young_modulus_pa)?;
    let sy = require_positive("yield_strength_pa", input.yield_strength_pa)?;
    let k = require_positive("effective_length_factor_k", input.effective_length_factor_k)?;
    let r_gyr = (i / a).sqrt();
    let slenderness = k * l / r_gyr;
    let critical_slenderness = (2.0 * PI * PI * e / sy).sqrt();
    let euler_load = PI * PI * e * i / (k * l).powi(2);
    let (critical_load, regime) = if slenderness >= critical_slenderness {
        (euler_load, "Euler elastic buckling")
    } else {
        let sigma_cr = sy * (1.0 - (sy * slenderness.powi(2)) / (4.0 * PI * PI * e));
        (sigma_cr * a, "Johnson parabolic inelastic buckling")
    };
    let steps = vec![
        step("Radius of gyration", "r = sqrt(I / A)", r_gyr, "m"),
        step(
            "Effective slenderness ratio",
            "lambda = K * L / r",
            slenderness,
            "1",
        ),
        step(
            "Transition slenderness",
            "lambda_c = sqrt(2 * pi^2 * E / S_y)",
            critical_slenderness,
            "1",
        ),
        step(
            "Euler critical load",
            "P_euler = pi^2 * E * I / (K * L)^2",
            euler_load,
            "N",
        ),
        step("Critical buckling load", "P_cr", critical_load, "N"),
    ];
    let valid_range = vec![range_check(
        "effective length factor K",
        k,
        "0.5 <= K <= 2.5",
        (0.5..=2.5).contains(&k),
    )];
    Ok(build_result(
        "column",
        regime,
        critical_load,
        "N",
        vec![
            ("critical_load_n", critical_load, "N"),
            ("euler_load_n", euler_load, "N"),
            ("slenderness_ratio", slenderness, "1"),
            ("transition_slenderness", critical_slenderness, "1"),
        ],
        steps,
        "Euler and J. B. Johnson column buckling equations (Timoshenko & Gere, Theory of Elastic Stability)",
        valid_range,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContactGeometry {
    SphereOnSphere,
    CylinderOnCylinder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContactStressInput {
    pub geometry: ContactGeometry,
    pub normal_load_n: f64,
    pub radius1_m: f64,
    pub radius2_m: Option<f64>,
    #[serde(default)]
    pub contact_length_m: Option<f64>,
    pub young_modulus1_pa: f64,
    pub poisson_ratio1: f64,
    pub young_modulus2_pa: f64,
    pub poisson_ratio2: f64,
}

pub fn contact_stress(input: &ContactStressInput) -> Result<HandCalcResult, HandCalcError> {
    let f = require_positive("normal_load_n", input.normal_load_n)?;
    let r1 = require_positive("radius1_m", input.radius1_m)?;
    let e1 = require_positive("young_modulus1_pa", input.young_modulus1_pa)?;
    let nu1 = require_poisson("poisson_ratio1", input.poisson_ratio1)?;
    let e2 = require_positive("young_modulus2_pa", input.young_modulus2_pa)?;
    let nu2 = require_poisson("poisson_ratio2", input.poisson_ratio2)?;
    let inv_r2 = match input.radius2_m {
        Some(r2) => 1.0 / require_positive("radius2_m", r2)?,
        None => 0.0,
    };
    let r_star = 1.0 / (1.0 / r1 + inv_r2);
    let e_star = 1.0 / ((1.0 - nu1 * nu1) / e1 + (1.0 - nu2 * nu2) / e2);
    match input.geometry {
        ContactGeometry::SphereOnSphere => {
            let a = (3.0 * f * r_star / (4.0 * e_star)).cbrt();
            let p_max = 3.0 * f / (2.0 * PI * a * a);
            let tau_max = 0.31 * p_max;
            let a_over_r = a / r_star;
            let steps = vec![
                step("Effective radius", "1/R* = 1/R1 + 1/R2", r_star, "m"),
                step(
                    "Effective modulus",
                    "1/E* = (1-nu1^2)/E1 + (1-nu2^2)/E2",
                    e_star,
                    "Pa",
                ),
                step(
                    "Contact patch radius",
                    "a = (3 * F * R* / (4 * E*))^(1/3)",
                    a,
                    "m",
                ),
                step(
                    "Peak Hertzian pressure",
                    "p_max = 3 * F / (2 * pi * a^2)",
                    p_max,
                    "Pa",
                ),
                step(
                    "Maximum subsurface shear stress",
                    "tau_max ~ 0.31 * p_max (for nu ~ 0.3)",
                    tau_max,
                    "Pa",
                ),
            ];
            let valid_range = vec![range_check(
                "contact radius ratio a/R*",
                a_over_r,
                "a/R* <= 0.1 for Hertzian half-space assumption",
                a_over_r <= 0.1,
            )];
            Ok(build_result(
                "contact_stress",
                "Hertzian spherical contact",
                p_max,
                "Pa",
                vec![
                    ("max_contact_pressure_pa", p_max, "Pa"),
                    ("contact_radius_m", a, "m"),
                    ("max_subsurface_shear_pa", tau_max, "Pa"),
                ],
                steps,
                "Hertz elastic contact theory (Johnson, Contact Mechanics)",
                valid_range,
            ))
        }
        ContactGeometry::CylinderOnCylinder => {
            let length = require_positive(
                "contact_length_m",
                input.contact_length_m.ok_or_else(|| {
                    HandCalcError::Unsupported(
                        "cylinder_on_cylinder contact requires contact_length_m".into(),
                    )
                })?,
            )?;
            let b = (4.0 * f * r_star / (PI * length * e_star)).sqrt();
            let p_max = 2.0 * f / (PI * b * length);
            let tau_max = 0.30 * p_max;
            let b_over_r = b / r_star;
            let steps = vec![
                step("Effective radius", "1/R* = 1/R1 + 1/R2", r_star, "m"),
                step(
                    "Effective modulus",
                    "1/E* = (1-nu1^2)/E1 + (1-nu2^2)/E2",
                    e_star,
                    "Pa",
                ),
                step(
                    "Contact half-width",
                    "b = sqrt(4 * F * R* / (pi * L * E*))",
                    b,
                    "m",
                ),
                step(
                    "Peak Hertzian pressure",
                    "p_max = 2 * F / (pi * b * L)",
                    p_max,
                    "Pa",
                ),
                step(
                    "Maximum subsurface shear stress",
                    "tau_max ~ 0.30 * p_max",
                    tau_max,
                    "Pa",
                ),
            ];
            let valid_range = vec![range_check(
                "contact half-width ratio b/R*",
                b_over_r,
                "b/R* <= 0.1 for Hertzian half-space assumption",
                b_over_r <= 0.1,
            )];
            Ok(build_result(
                "contact_stress",
                "Hertzian cylindrical line contact",
                p_max,
                "Pa",
                vec![
                    ("max_contact_pressure_pa", p_max, "Pa"),
                    ("contact_half_width_m", b, "m"),
                    ("max_subsurface_shear_pa", tau_max, "Pa"),
                ],
                steps,
                "Hertz elastic contact theory (Johnson, Contact Mechanics)",
                valid_range,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hand_calc::compare_with_solve;

    #[test]
    fn cantilever_beam_exact_deflection_and_frequency() {
        let res = beam(&BeamInput {
            support: BeamSupport::CantileverPointEnd,
            length_m: 1.0,
            width_m: 0.04,
            height_m: 0.04,
            young_modulus_pa: 2.1e11,
            total_load_n: 100.0,
            density_kg_m3: Some(7850.0),
        })
        .unwrap();
        let i = 0.04_f64.powi(4) / 12.0;
        let expected_w = 100.0 / (3.0 * 2.1e11 * i);
        assert!((res.primary_value - expected_w).abs() / expected_w < 1e-12);
        assert!(res.within_valid_range);
        assert!(res.outputs.contains_key("first_natural_frequency_hz"));
        assert!(!res.steps.is_empty());
    }

    #[test]
    fn all_ten_hand_calc_domains_evaluate_and_check_ranges() {
        let p = plate(&PlateInput {
            geometry: PlateGeometry::CircularClamped,
            span_or_radius_m: 0.2,
            thickness_m: 0.01,
            pressure_pa: 1e4,
            young_modulus_pa: 2e11,
            poisson_ratio: 0.3,
        })
        .unwrap();
        assert!(p.within_valid_range);

        let b = bolt(&BoltInput {
            tensile_stress_area_m2: 84.3e-6,
            preload_n: 40_000.0,
            external_axial_load_n: 10_000.0,
            external_shear_load_n: 5_000.0,
            bolt_stiffness_n_m: 5e8,
            member_stiffness_n_m: 1.5e9,
            proof_strength_pa: 600e6,
        })
        .unwrap();
        assert!(b.within_valid_range);

        let w = weld(&WeldInput {
            leg_size_m: 0.006,
            total_length_m: 0.2,
            shear_force_n: 20_000.0,
            bending_moment_n_m: 500.0,
            section_modulus_m3: 2e-5,
        })
        .unwrap();
        assert!(w.within_valid_range);

        let s = shaft(&ShaftInput {
            outer_diameter_m: 0.04,
            inner_diameter_m: 0.0,
            length_m: 0.6,
            torque_n_m: 300.0,
            bending_moment_n_m: 400.0,
            young_modulus_pa: 2.1e11,
            poisson_ratio: 0.3,
            density_kg_m3: Some(7850.0),
        })
        .unwrap();
        assert!(s.within_valid_range);

        let brg = bearing(&BearingInput {
            bearing_type: BearingType::Ball,
            dynamic_load_rating_n: 30_000.0,
            equivalent_load_n: 3_000.0,
            speed_rpm: 1500.0,
        })
        .unwrap();
        assert!((brg.outputs["l10_million_revolutions"].value - 1000.0).abs() < 1e-9);

        let sp = spring(&SpringInput {
            wire_diameter_m: 0.004,
            mean_coil_diameter_m: 0.032,
            active_coils: 8.0,
            shear_modulus_pa: 79e9,
            axial_load_n: 200.0,
        })
        .unwrap();
        assert!(sp.within_valid_range);

        let pv = pressure_vessel(&PressureVesselInput {
            kind: VesselKind::ThickCylinderLame,
            inner_radius_m: 0.1,
            outer_radius_m: 0.15,
            internal_pressure_pa: 50e6,
            external_pressure_pa: 0.0,
        })
        .unwrap();
        assert!((pv.primary_value - 130e6).abs() / 130e6 < 1e-9);

        let col = column(&ColumnInput {
            length_m: 2.0,
            area_m2: 1e-3,
            second_moment_m4: 1e-7,
            young_modulus_pa: 2e11,
            yield_strength_pa: 250e6,
            effective_length_factor_k: 1.0,
        })
        .unwrap();
        assert!(col.within_valid_range);

        let ct = contact_stress(&ContactStressInput {
            geometry: ContactGeometry::SphereOnSphere,
            normal_load_n: 1000.0,
            radius1_m: 0.02,
            radius2_m: None,
            contact_length_m: None,
            young_modulus1_pa: 2.1e11,
            poisson_ratio1: 0.3,
            young_modulus2_pa: 2.1e11,
            poisson_ratio2: 0.3,
        })
        .unwrap();
        assert!(ct.within_valid_range);

        let pass_check = compare_with_solve(&pv, 132e6, 0.15).unwrap();
        assert_eq!(pass_check.outcome.verdict, crate::Verdict::Pass);
        let warn_check = compare_with_solve(&pv, 200e6, 0.15).unwrap();
        assert_eq!(warn_check.outcome.verdict, crate::Verdict::Warn);
    }
}
