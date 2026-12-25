use super::{
    interactions::{INTERACTIONS, InteractionName},
    *,
};
use crate::{
    CaseError,
    case::{
        document::{AXES, distinct, document_version, nonempty, region},
        reader::{Fields, Value},
    },
};

const NAMES: usize = 4096;
const STEPS: usize = 64;
pub(super) const TABLE_ROWS: usize = 4096;
const SENTENCE_BYTES: usize = 2000;
const TEMPERATURE_K: (f64, f64) = (0., 1e5);
const LENGTH_M: (f64, f64) = (1e-9, 1e5);
const MODES: u32 = 200;

impl GeneralCase {
    pub fn parse(bytes: &[u8]) -> Result<Self, CaseError> {
        let version = document_version(bytes)?;
        if version != VERSION {
            return Err(CaseError::UnsupportedVersion {
                found: version.to_string(),
            });
        }
        let mut fields = Value::parse(bytes)?.fields()?;
        fields.required("version")?;
        let case = Self {
            version,
            intent: sentence(fields.required("intent")?)?,
            materials: some(fields.required("materials")?, NAMES, material)?,
            bodies: some(fields.required("bodies")?, NAMES, body)?,
            interactions: any(&mut fields, "interactions", NAMES, interaction)?,
            steps: some(fields.required("steps")?, STEPS, step)?,
            outputs: any(&mut fields, "outputs", NAMES, output)?,
            engine: fields
                .optional("engine")
                .map(engine)
                .transpose()?
                .unwrap_or_default(),
            capability: Capability::LinearStaticSolid,
        };
        fields.finish()?;
        case.checked()
    }
}

fn bounded(value: Value, limit: usize) -> Result<Vec<Value>, CaseError> {
    let field = value.path().to_owned();
    let items = value.list()?;
    if items.len() > limit {
        return Err(CaseError::OutOfRange {
            field: format!("the number of entries in {field}"),
            value: items.len() as f64,
            range: format!("at most {limit}"),
        });
    }
    Ok(items)
}

pub(super) fn some<T>(
    value: Value,
    limit: usize,
    read: fn(Value) -> Result<T, CaseError>,
) -> Result<Vec<T>, CaseError> {
    let field = value.path().to_owned();
    let items = bounded(value, limit)?;
    if items.is_empty() {
        return Err(CaseError::WrongType {
            field,
            expected: "a nonempty list",
        });
    }
    items.into_iter().map(read).collect()
}

fn any<T>(
    fields: &mut Fields,
    name: &'static str,
    limit: usize,
    read: fn(Value) -> Result<T, CaseError>,
) -> Result<Vec<T>, CaseError> {
    fields.optional(name).map_or(Ok(Vec::new()), |value| {
        bounded(value, limit)?.into_iter().map(read).collect()
    })
}

fn sentence(value: Value) -> Result<String, CaseError> {
    let field = value.path().to_owned();
    let text = value.text()?;
    if text.trim().is_empty() || text.len() > SENTENCE_BYTES {
        return Err(CaseError::WrongType {
            field,
            expected: "a text of 1 to 2000 bytes",
        });
    }
    Ok(text)
}

pub(super) fn optional<T>(
    fields: &mut Fields,
    name: &'static str,
    read: impl FnOnce(Value) -> Result<T, CaseError>,
) -> Result<Option<T>, CaseError> {
    fields.optional(name).map(read).transpose()
}

pub(super) fn object<T>(
    value: Value,
    read: impl FnOnce(&mut Fields) -> Result<T, CaseError>,
) -> Result<T, CaseError> {
    let mut fields = value.fields()?;
    let result = read(&mut fields)?;
    fields.finish()?;
    Ok(result)
}

pub(super) fn temperature(value: Value) -> Result<f64, CaseError> {
    value.within(TEMPERATURE_K.0, TEMPERATURE_K.1)
}

fn numbers<const N: usize>(
    value: Value,
    expected: &'static str,
    read: impl Fn(Value) -> Result<f64, CaseError>,
) -> Result<[f64; N], CaseError> {
    let field = value.path().to_owned();
    let list = value
        .list()?
        .into_iter()
        .map(read)
        .collect::<Result<Vec<_>, _>>()?;
    list.try_into()
        .map_err(|_| CaseError::WrongType { field, expected })
}

fn vector(value: Value, limit: f64) -> Result<[f64; 3], CaseError> {
    numbers(value, "three numbers", |item| item.within(-limit, limit))
}

pub(super) fn nonzero_vector(value: Value, limit: f64) -> Result<[f64; 3], CaseError> {
    let field = value.path().to_owned();
    let found = vector(value, limit)?;
    if found == [0.; 3] {
        return Err(CaseError::WrongType {
            field,
            expected: "three numbers with at least one nonzero",
        });
    }
    Ok(found)
}

fn material(value: Value) -> Result<Material, CaseError> {
    object(value, |fields| {
        for (key, reason) in [
            (
                "mfront",
                "a user MFront library. The offline receipt has runtime libraries only. Choose a built-in material with a verified parameter range",
            ),
            (
                "concrete_damage",
                "crack softening in concrete. Use continuum_index for the elastic onset check or a validated damage law with fracture energy and element length",
            ),
            (
                "soil_plasticity",
                "history-dependent soil yield. Choose a drained stress assessment or supply a calibrated flow rule in a solver that supports compaction",
            ),
            (
                "pore_flow",
                "transient pore flow. The porous strength check accepts a prescribed uniform pore pressure. Flow needs a hydraulic field and drainage conditions",
            ),
        ] {
            if fields.optional(key).is_some() {
                return Err(CaseError::UnsupportedAnalysis(reason.into()));
            }
        }
        Ok(Material {
            name: region(fields.required("name")?)?,
            density_kg_m3: optional(fields, "density_kg_m3", |v| v.within(1e-3, 3e4))?,
            elastic: optional(fields, "elastic", |value| {
                object(value, |fields| {
                    Ok(Elastic {
                        young_modulus_pa: fields.required("young_modulus_pa")?.within(1e3, 2e12)?,
                        poisson_ratio: fields.required("poisson_ratio")?.between(-1., 0.5)?,
                    })
                })
            })?,
            plastic: optional(fields, "plastic", plastic)?,
            thermal: optional(fields, "thermal", |value| {
                object(value, |fields| {
                    Ok(Thermal {
                        conductivity_w_m_k: fields
                            .required("conductivity_w_m_k")?
                            .within(1e-4, 1e4)?,
                        specific_heat_j_kg_k: optional(fields, "specific_heat_j_kg_k", |v| {
                            v.within(1., 1e5)
                        })?,
                    })
                })
            })?,
            expansion: optional(fields, "expansion", |value| {
                object(value, |fields| {
                    Ok(Expansion {
                        coefficient_per_k: fields
                            .required("coefficient_per_k")?
                            .within(-1e-2, 1e-2)?,
                        stress_free_temperature_k: temperature(
                            fields.required("stress_free_temperature_k")?,
                        )?,
                    })
                })
            })?,
            fluid: optional(fields, "fluid", |value| {
                object(value, |fields| {
                    Ok(FluidLaw {
                        kinematic_viscosity_m2_s: fields
                            .required("kinematic_viscosity_m2_s")?
                            .within(1e-9, 1e2)?,
                        prandtl_number: optional(fields, "prandtl_number", |v| {
                            v.within(1e-4, 1e6)
                        })?,
                        volume_expansion_per_k: optional(fields, "volume_expansion_per_k", |v| {
                            v.within(1e-8, 1.)
                        })?,
                    })
                })
            })?,
            fatigue: optional(fields, "fatigue", fatigue_law)?,
            origin: optional(fields, "origin", origin)?,
            elastic_temperature: optional(
                fields,
                "elastic_temperature",
                materials::parse_elastic_temperature,
            )?,
            orthotropic: optional(fields, "orthotropic", materials::parse_orthotropic)?,
            anisotropic: optional(fields, "anisotropic", materials::parse_anisotropic)?,
            creep: optional(fields, "creep", materials::parse_creep)?,
            rate_dependent: optional(fields, "rate_dependent", materials::parse_rate_dependent)?,
            hyperelastic: optional(fields, "hyperelastic", materials::parse_hyperelastic)?,
            hyperfoam: optional(fields, "hyperfoam", materials::parse_hyperfoam)?,
            viscoelastic: optional(fields, "viscoelastic", materials::parse_viscoelastic)?,
            user_law: optional(fields, "user_law", materials::parse_user_law)?,
        })
    })
}

fn plastic(value: Value) -> Result<Plastic, CaseError> {
    object(value, |fields| {
        let hardening = fields.required("hardening")?.choice(&[
            ("isotropic", Hardening::Isotropic),
            ("kinematic", Hardening::Kinematic),
            ("combined", Hardening::Combined),
        ])?;
        let value = fields.required("curve")?;
        let field = value.path().to_owned();
        let curve = some(value, TABLE_ROWS, |value| {
            object(value, |fields| {
                Ok(YieldPoint {
                    plastic_strain: fields.required("plastic_strain")?.within(0., 10.)?,
                    true_stress_pa: fields.required("true_stress_pa")?.within(1., 1e11)?,
                    temperature_k: optional(fields, "temperature_k", temperature)?,
                })
            })
        })?;
        let has_temps = curve.iter().any(|p| p.temperature_k.is_some());
        if has_temps {
            if !curve.iter().all(|p| p.temperature_k.is_some()) {
                return Err(CaseError::WrongType {
                    field,
                    expected: "either every plastic point has temperature_k or none does",
                });
            }
        } else {
            if curve[0].plastic_strain != 0.
                || curve
                    .windows(2)
                    .any(|pair| pair[1].plastic_strain <= pair[0].plastic_strain)
            {
                return Err(CaseError::WrongType {
                    field,
                    expected: "a curve that starts at zero plastic strain and has rising strains",
                });
            }
            if curve
                .windows(2)
                .any(|pair| pair[1].true_stress_pa < pair[0].true_stress_pa)
            {
                return Err(CaseError::WrongType {
                    field,
                    expected: "a curve of true stress that never falls, because a softening material needs a method that Isogaze does not have",
                });
            }
        }
        let cyclic_hardening = materials::parse_optional_yield_curve(fields, "cyclic_hardening")?;
        Ok(Plastic {
            hardening,
            curve,
            cyclic_hardening,
        })
    })
}

fn fatigue_law(value: Value) -> Result<FatigueLaw, CaseError> {
    object(value, |fields| {
        Ok(FatigueLaw {
            ultimate_strength_pa: optional(fields, "ultimate_strength_pa", |v| {
                v.within(1e4, 1e11)
            })?,
            yield_strength_pa: optional(fields, "yield_strength_pa", |v| v.within(1e4, 1e11))?,
            sn_coefficient_pa: optional(fields, "sn_coefficient_pa", |v| v.within(1e4, 1e12))?,
            sn_exponent: optional(fields, "sn_exponent", |v| v.within(-1.0, -1e-4))?,
            endurance_limit_pa: optional(fields, "endurance_limit_pa", |v| v.within(0., 1e11))?,
            endurance_cycles: optional(fields, "endurance_cycles", |v| v.within(1e3, 1e12))?,
            ductility_coefficient: optional(fields, "ductility_coefficient", |v| {
                v.within(1e-4, 100.)
            })?,
            ductility_exponent: optional(fields, "ductility_exponent", |v| v.within(-2.0, -1e-3))?,
            cyclic_strength_coefficient_pa: optional(
                fields,
                "cyclic_strength_coefficient_pa",
                |v| v.within(1e4, 1e12),
            )?,
            cyclic_hardening_exponent: optional(fields, "cyclic_hardening_exponent", |v| {
                v.within(1e-3, 1.0)
            })?,
            scatter_log10_std: optional(fields, "scatter_log10_std", |v| v.within(0., 2.0))?,
            source: optional(fields, "source", sentence)?,
        })
    })
}

fn origin(value: Value) -> Result<MaterialOrigin, CaseError> {
    let range = |value: Value| {
        let field = value.path().to_owned();
        let found = numbers::<2>(value, "a minimum and a maximum", |item| {
            item.within(0., 1e12)
        })?;
        if found[0] > found[1] {
            return Err(CaseError::WrongType {
                field,
                expected: "a minimum and a maximum, in this order",
            });
        }
        Ok(found)
    };
    object(value, |fields| {
        Ok(MaterialOrigin {
            record: optional(fields, "record", sentence)?,
            record_digest: optional(fields, "record_digest", sentence)?,
            operating_temperature_k: optional(fields, "operating_temperature_k", temperature)?,
            thickness_m: optional(fields, "thickness_m", |v| v.within(LENGTH_M.0, LENGTH_M.1))?,
            valid: optional(fields, "valid", |value| {
                object(value, |fields| {
                    Ok(ValidRange {
                        temperature_k: optional(fields, "temperature_k", range)?,
                        thickness_m: optional(fields, "thickness_m", range)?,
                        plastic_strain: optional(fields, "plastic_strain", range)?,
                    })
                })
            })?,
            strength_pa: optional(fields, "strength_pa", |v| v.within(1., 1e11))?,
            strength_is_lower_bound: optional(fields, "strength_is_lower_bound", Value::flag)?,
        })
    })
}

fn body(value: Value) -> Result<Body, CaseError> {
    object(value, |fields| {
        Ok(Body {
            name: region(fields.required("name")?)?,
            regions: some(fields.required("regions")?, NAMES, region)?,
            material: region(fields.required("material")?)?,
            section: optional(fields, "section", section)?,
            plies: any(fields, "plies", 256, ply)?,
            solid_order: optional(fields, "solid_order", |v| v.integer(1, 2).map(|n| n as u8))?,
            initial_temperature_k: optional(fields, "initial_temperature_k", temperature)?,
            orientation: optional(fields, "orientation", materials::parse_orientation)?,
        })
    })
}

fn interaction(value: Value) -> Result<Interaction, CaseError> {
    object(value, |fields| {
        match fields.required("kind")?.choice(&INTERACTIONS)? {
            InteractionName::Bonded => {
                let value = fields.required("bodies")?;
                let field = value.path().to_owned();
                let bodies = some(value, NAMES, region)?;
                distinct(bodies.iter())?;
                if bodies.len() < 2 {
                    return Err(CaseError::WrongType {
                        field,
                        expected: "a list of at least two bodies",
                    });
                }
                Ok(Interaction::Bonded { bodies })
            }
            InteractionName::Contact => interactions::contact(fields),
            InteractionName::Bolt => interactions::bolt(fields),
            InteractionName::Joint => interactions::joint(fields, vector, nonzero_vector),
        }
    })
}

#[derive(Clone, Copy)]
enum AnalysisName {
    Static,
    Visco,
    Frequency,
    Buckling,
    Harmonic,
    Transient,
    RandomVibration,
    ResponseSpectrum,
    Fatigue,
    SteadyHeat,
    TransientHeat,
    SteadyFlow,
    NaturalConvection,
}

fn step(value: Value) -> Result<Step, CaseError> {
    object(value, |fields| {
        Ok(Step {
            name: region(fields.required("name")?)?,
            after: optional(fields, "after", region)?,
            analysis: analysis(fields)?,
            conditions: any(fields, "conditions", NAMES, condition)?,
        })
    })
}

fn analysis(fields: &mut Fields) -> Result<Analysis, CaseError> {
    let modes = |fields: &mut Fields| fields.required("modes")?.integer(1, MODES);
    Ok(
        match fields.required("analysis")?.choice(&[
            ("static", AnalysisName::Static),
            ("visco", AnalysisName::Visco),
            ("frequency", AnalysisName::Frequency),
            ("buckling", AnalysisName::Buckling),
            ("harmonic", AnalysisName::Harmonic),
            ("transient", AnalysisName::Transient),
            ("random_vibration", AnalysisName::RandomVibration),
            ("response_spectrum", AnalysisName::ResponseSpectrum),
            ("fatigue", AnalysisName::Fatigue),
            ("steady_heat", AnalysisName::SteadyHeat),
            ("transient_heat", AnalysisName::TransientHeat),
            ("steady_flow", AnalysisName::SteadyFlow),
            ("natural_convection", AnalysisName::NaturalConvection),
        ])? {
            AnalysisName::Static => Analysis::Static {
                displacement: fields.required("displacement")?.choice(&[
                    ("small", DisplacementTheory::Small),
                    ("large", DisplacementTheory::Large),
                ])?,
                increments: optional(fields, "increments", increments)?,
                dynamic_start_s: optional(fields, "dynamic_start_s", |v| v.within(1e-9, 1e4))?,
            },
            AnalysisName::Visco => Analysis::Visco {
                displacement: fields.required("displacement")?.choice(&[
                    ("small", DisplacementTheory::Small),
                    ("large", DisplacementTheory::Large),
                ])?,
                duration_s: fields.required("duration_s")?.within(1e-9, 1e10)?,
                increments: optional(fields, "increments", increments)?,
            },
            AnalysisName::Frequency => Analysis::Frequency {
                modes: modes(fields)?,
                covers_up_to_hz: optional(fields, "covers_up_to_hz", |v| v.within(1e-6, 1e9))?,
                rigid_body_modes: optional(fields, "rigid_body_modes", |v| v.integer(0, 6))?
                    .unwrap_or(0),
                operating_speed_rad_s: optional(fields, "operating_speed_rad_s", |v| {
                    v.within(0., 1e6)
                })?,
                cyclic_symmetry: optional(fields, "cyclic_symmetry", cyclic_symmetry)?,
                mass_scaling_time_s: optional(fields, "mass_scaling_time_s", |v| {
                    v.within(1e-15, 1.0)
                })?,
            },
            AnalysisName::Buckling => Analysis::Buckling {
                modes: modes(fields)?,
            },
            AnalysisName::Harmonic => {
                let from_hz = fields.required("from_hz")?.within(1e-6, 1e9)?;
                let value = fields.required("to_hz")?;
                let field = value.path().to_owned();
                let to_hz = value.within(1e-6, 1e9)?;
                if to_hz <= from_hz {
                    return Err(CaseError::OutOfRange {
                        field,
                        value: to_hz,
                        range: format!("above from_hz, which is {from_hz}"),
                    });
                }
                Analysis::Harmonic {
                    from_hz,
                    to_hz,
                    points: fields.required("points")?.integer(2, 1000)?,
                    damping_ratio: fields.required("damping_ratio")?.within(1e-5, 0.5)?,
                    damping_source: optional(fields, "damping_source", sentence)?,
                    base_acceleration: optional(fields, "base_acceleration", |value| {
                        object(value, |fields| {
                            Ok(BaseAcceleration {
                                vector_m_s2: nonzero_vector(fields.required("vector_m_s2")?, 1e9)?,
                            })
                        })
                    })?,
                }
            }
            AnalysisName::Transient => {
                let method = fields.required("method")?.choice(&[
                    ("modal", TransientMethod::Modal),
                    ("direct", TransientMethod::Direct),
                ])?;
                let duration_s = fields.required("duration_s")?.within(1e-9, 1e6)?;
                let time_step_s = fields
                    .required("time_step_s")?
                    .within(duration_s * 1e-6, duration_s)?;
                let damping_ratio = optional(fields, "damping_ratio", |v| v.within(0., 0.99))?;
                let rayleigh_alpha_per_s =
                    optional(fields, "rayleigh_alpha_per_s", |v| v.within(0., 1e6))?;
                let rayleigh_beta_s = optional(fields, "rayleigh_beta_s", |v| v.within(0., 1e2))?;
                let damping_source = optional(fields, "damping_source", sentence)?;
                let base_acceleration = optional(fields, "base_acceleration", |value| {
                    object(value, |fields| {
                        Ok(BaseAcceleration {
                            vector_m_s2: nonzero_vector(fields.required("vector_m_s2")?, 1e9)?,
                        })
                    })
                })?;
                let base_history = any(fields, "base_history", TABLE_ROWS, history_point)?;
                if base_history
                    .windows(2)
                    .any(|pair| pair[1].time_s <= pair[0].time_s)
                {
                    return Err(CaseError::WrongType {
                        field: "base_history".into(),
                        expected: "a history with rising times",
                    });
                }
                Analysis::Transient {
                    method,
                    duration_s,
                    time_step_s,
                    damping_ratio,
                    rayleigh_alpha_per_s,
                    rayleigh_beta_s,
                    damping_source,
                    base_acceleration,
                    base_history,
                }
            }
            AnalysisName::RandomVibration => {
                let from_hz = fields.required("from_hz")?.within(1e-6, 1e9)?;
                let value = fields.required("to_hz")?;
                let field = value.path().to_owned();
                let to_hz = value.within(1e-6, 1e9)?;
                if to_hz <= from_hz {
                    return Err(CaseError::OutOfRange {
                        field,
                        value: to_hz,
                        range: format!("above from_hz, which is {from_hz}"),
                    });
                }
                let psd_value = fields.required("psd_points")?;
                let psd_field = psd_value.path().to_owned();
                let psd_points = some(psd_value, TABLE_ROWS, |value| {
                    object(value, |fields| {
                        Ok(PsdPoint {
                            frequency_hz: fields.required("frequency_hz")?.within(1e-6, 1e9)?,
                            value_m2_s4_hz: fields.required("value_m2_s4_hz")?.within(0., 1e12)?,
                        })
                    })
                })?;
                if psd_points.len() < 2
                    || psd_points
                        .windows(2)
                        .any(|pair| pair[1].frequency_hz <= pair[0].frequency_hz)
                {
                    return Err(CaseError::WrongType {
                        field: psd_field,
                        expected: "at least two PSD points with rising frequencies",
                    });
                }
                Analysis::RandomVibration {
                    from_hz,
                    to_hz,
                    damping_ratio: fields.required("damping_ratio")?.within(1e-5, 0.5)?,
                    damping_source: optional(fields, "damping_source", sentence)?,
                    direction: nonzero_vector(fields.required("direction")?, 1e6)?,
                    psd_points,
                }
            }
            AnalysisName::ResponseSpectrum => {
                let combination = fields.required("combination")?.choice(&[
                    ("srss", SpectrumCombination::Srss),
                    ("cqc", SpectrumCombination::Cqc),
                ])?;
                let sp_value = fields.required("spectrum_points")?;
                let sp_field = sp_value.path().to_owned();
                let spectrum_points = some(sp_value, TABLE_ROWS, |value| {
                    object(value, |fields| {
                        Ok(SpectrumPoint {
                            frequency_hz: fields.required("frequency_hz")?.within(1e-6, 1e9)?,
                            acceleration_m_s2: fields
                                .required("acceleration_m_s2")?
                                .within(0., 1e9)?,
                        })
                    })
                })?;
                if spectrum_points.len() < 2
                    || spectrum_points
                        .windows(2)
                        .any(|pair| pair[1].frequency_hz <= pair[0].frequency_hz)
                {
                    return Err(CaseError::WrongType {
                        field: sp_field,
                        expected: "at least two spectrum points with rising frequencies",
                    });
                }
                Analysis::ResponseSpectrum {
                    combination,
                    damping_ratio: fields.required("damping_ratio")?.within(1e-5, 0.5)?,
                    damping_source: optional(fields, "damping_source", sentence)?,
                    direction: nonzero_vector(fields.required("direction")?, 1e6)?,
                    spectrum_points,
                }
            }
            AnalysisName::Fatigue => {
                let method = fields.required("method")?.choice(&[
                    ("stress_life", FatigueMethod::StressLife),
                    ("strain_life", FatigueMethod::StrainLife),
                    (
                        "multiaxial_critical_plane",
                        FatigueMethod::MultiaxialCriticalPlane,
                    ),
                    ("weld_hot_spot", FatigueMethod::WeldHotSpot),
                    ("vibration_dirlik", FatigueMethod::VibrationDirlik),
                    ("vibration_narrow_band", FatigueMethod::VibrationNarrowBand),
                ])?;
                let mean_stress = optional(fields, "mean_stress", |v| {
                    v.choice(&[
                        ("none", MeanStressCorrection::None),
                        ("goodman", MeanStressCorrection::Goodman),
                        ("gerber", MeanStressCorrection::Gerber),
                        ("swt", MeanStressCorrection::Swt),
                    ])
                })?;
                let load_ratio = optional(fields, "load_ratio", |v| v.within(-10., 0.99))?;
                let load_history =
                    any(fields, "load_history", TABLE_ROWS, |v| v.within(-1e6, 1e6))?;
                Analysis::Fatigue {
                    method,
                    mean_stress,
                    load_ratio,
                    load_history,
                    surface_factor: optional(fields, "surface_factor", |v| v.within(0.1, 1.5))?,
                    surface_source: optional(fields, "surface_source", sentence)?,
                    size_factor: optional(fields, "size_factor", |v| v.within(0.1, 1.5))?,
                    size_source: optional(fields, "size_source", sentence)?,
                    stress_concentration_kt: optional(fields, "stress_concentration_kt", |v| {
                        v.within(1.0, 20.0)
                    })?,
                    weld_class_fat_mpa: optional(fields, "weld_class_fat_mpa", |v| {
                        v.within(20.0, 200.0)
                    })?,
                    weld_slope: optional(fields, "weld_slope", |v| v.within(1.0, 10.0))?,
                    weld_source: optional(fields, "weld_source", sentence)?,
                    survival_probability: optional(fields, "survival_probability", |v| {
                        v.between(0.01, 0.9999)
                    })?,
                    exposure_time_s: optional(fields, "exposure_time_s", |v| v.within(1e-3, 1e12))?,
                }
            }
            AnalysisName::SteadyHeat => Analysis::SteadyHeat,
            AnalysisName::TransientHeat => {
                let duration_s = fields.required("duration_s")?.within(1e-9, 1e10)?;
                Analysis::TransientHeat {
                    duration_s,
                    time_step_s: fields
                        .required("time_step_s")?
                        .within(duration_s * 1e-5, duration_s)?,
                }
            }
            AnalysisName::SteadyFlow => Analysis::SteadyFlow,
            AnalysisName::NaturalConvection => Analysis::NaturalConvection {
                gravity_m_s2: nonzero_vector(fields.required("gravity_m_s2")?, 1e4)?,
                reference_temperature_k: temperature(fields.required("reference_temperature_k")?)?,
            },
        },
    )
}

const LARGEST_INCREMENT: f64 = 0.5;

fn cyclic_symmetry(value: Value) -> Result<CyclicSymmetry, CaseError> {
    object(value, |fields| {
        let sectors = fields.required("sectors")?.integer(2, 360)?;
        let max_nd = sectors / 2;
        Ok(CyclicSymmetry {
            sectors,
            axis: nonzero_vector(fields.required("axis")?, 1e6)?,
            origin_m: vector(fields.required("origin_m")?, 1e6)?,
            nodal_diameter: fields.required("nodal_diameter")?.integer(0, max_nd)?,
        })
    })
}

fn history_point(value: Value) -> Result<HistoryPoint, CaseError> {
    object(value, |fields| {
        Ok(HistoryPoint {
            time_s: fields.required("time_s")?.within(0., 1e10)?,
            factor: fields.required("factor")?.within(-1e6, 1e6)?,
        })
    })
}

fn increments(value: Value) -> Result<Increments, CaseError> {
    let field = value.path().to_owned();
    let found = object(value, |fields| {
        Ok(Increments {
            first: fields.required("first")?.within(1e-9, 1.)?,
            smallest: fields.required("smallest")?.within(1e-12, 1.)?,
            largest: fields.required("largest")?.within(1e-9, 1.)?,
            limit: fields.required("limit")?.integer(1, 100_000)?,
        })
    })?;
    if found.smallest > found.first || found.first > found.largest {
        return Err(CaseError::WrongType {
            field,
            expected: "increments with smallest at most first and first at most largest",
        });
    }
    if found.largest > LARGEST_INCREMENT || found.largest * f64::from(found.limit) < 1. {
        return Err(CaseError::WrongType {
            field,
            expected: "increments with largest at most 0.5, so that a step has at least two of them, and a limit that is high enough to reach the full load",
        });
    }
    Ok(found)
}

#[derive(Clone, Copy)]
enum ConditionName {
    Fixed,
    UniformDisplacement,
    Displacement,
    SurfaceForce,
    Moment,
    Pressure,
    Centrifugal,
    Free,
    UniformTemperature,
    Temperature,
    HeatFlux,
    Convection,
    HeatSource,
    Adiabatic,
    VelocityInlet,
    PressureOutlet,
    NoSlipWall,
    SlipWall,
    MovingWall,
    RotatingWall,
}

fn condition(value: Value) -> Result<Condition, CaseError> {
    let field = value.path().to_owned();
    object(value, |fields| {
        let target = match (fields.optional("region"), fields.optional("body")) {
            (Some(name), None) => Target::Region(region(name)?),
            (None, Some(name)) => Target::Body(region(name)?),
            _ => {
                return Err(CaseError::WrongType {
                    field,
                    expected: "a condition with either a region or a body",
                });
            }
        };
        let kind = condition_kind(fields)?;
        let is_on_body = matches!(target, Target::Body(_));
        let needs_body = matches!(
            kind,
            ConditionKind::UniformTemperature { .. }
                | ConditionKind::HeatSource { .. }
                | ConditionKind::Centrifugal { .. }
        );
        if is_on_body != needs_body {
            return Err(CaseError::WrongType {
                field,
                expected: if needs_body {
                    "a condition on a body, because it acts on a volume"
                } else {
                    "a condition on a region, because it acts on a surface"
                },
            });
        }
        let history = any(fields, "history", TABLE_ROWS, |value| {
            object(value, |fields| {
                Ok(HistoryPoint {
                    time_s: fields.required("time_s")?.within(0., 1e10)?,
                    factor: fields.required("factor")?.within(-1e6, 1e6)?,
                })
            })
        })?;
        if history
            .windows(2)
            .any(|pair| pair[1].time_s <= pair[0].time_s)
        {
            return Err(CaseError::WrongType {
                field,
                expected: "a condition whose history has rising times",
            });
        }
        Ok(Condition {
            target,
            kind,
            history,
        })
    })
}

fn condition_kind(fields: &mut Fields) -> Result<ConditionKind, CaseError> {
    if let Some(value) = fields.optional("moving_wall") {
        return object(value, moving_wall);
    }
    if let Some(value) = fields.optional("rotating_wall") {
        return object(value, rotating_wall);
    }
    Ok(
        match fields.required("condition")?.choice(&[
            ("fixed", ConditionName::Fixed),
            ("uniform_displacement", ConditionName::UniformDisplacement),
            ("displacement", ConditionName::Displacement),
            ("surface_force", ConditionName::SurfaceForce),
            ("moment", ConditionName::Moment),
            ("pressure", ConditionName::Pressure),
            ("centrifugal", ConditionName::Centrifugal),
            ("free", ConditionName::Free),
            ("uniform_temperature", ConditionName::UniformTemperature),
            ("temperature", ConditionName::Temperature),
            ("heat_flux", ConditionName::HeatFlux),
            ("convection", ConditionName::Convection),
            ("heat_source", ConditionName::HeatSource),
            ("adiabatic", ConditionName::Adiabatic),
            ("velocity_inlet", ConditionName::VelocityInlet),
            ("pressure_outlet", ConditionName::PressureOutlet),
            ("no_slip_wall", ConditionName::NoSlipWall),
            ("slip_wall", ConditionName::SlipWall),
            ("moving_wall", ConditionName::MovingWall),
            ("rotating_wall", ConditionName::RotatingWall),
        ])? {
            ConditionName::Fixed => ConditionKind::Fixed {
                axes: axes(fields.required("axes")?)?,
            },
            ConditionName::UniformDisplacement => ConditionKind::UniformDisplacement {
                axes: axes(fields.required("axes")?)?,
            },
            ConditionName::Displacement => ConditionKind::Displacement {
                displacement_m: components(fields.required("displacement_m")?)?,
            },
            ConditionName::SurfaceForce => ConditionKind::SurfaceForce {
                force_n: nonzero_vector(fields.required("force_n")?, 1e12)?,
            },
            ConditionName::Moment => ConditionKind::Moment {
                vector_n_m: nonzero_vector(fields.required("vector_n_m")?, 1e12)?,
            },
            ConditionName::Pressure => ConditionKind::Pressure {
                pressure_pa: fields.required("pressure_pa")?.within(-1e12, 1e12)?,
            },
            ConditionName::Centrifugal => ConditionKind::Centrifugal {
                origin_m: vector(fields.required("origin_m")?, 1e6)?,
                axis: nonzero_vector(fields.required("axis")?, 1e6)?,
                rad_s: fields.required("rad_s")?.within(0., 1e6)?,
            },
            ConditionName::Free => ConditionKind::Free,
            ConditionName::UniformTemperature => ConditionKind::UniformTemperature {
                temperature_k: temperature(fields.required("temperature_k")?)?,
            },
            ConditionName::Temperature => ConditionKind::Temperature {
                temperature_k: temperature(fields.required("temperature_k")?)?,
            },
            ConditionName::HeatFlux => ConditionKind::HeatFlux {
                heat_flux_w_m2: fields.required("heat_flux_w_m2")?.within(-1e12, 1e12)?,
            },
            ConditionName::Convection => ConditionKind::Convection {
                film_coefficient_w_m2_k: fields
                    .required("film_coefficient_w_m2_k")?
                    .within(1e-6, 1e9)?,
                ambient_temperature_k: temperature(fields.required("ambient_temperature_k")?)?,
            },
            ConditionName::HeatSource => ConditionKind::HeatSource {
                heat_source_w_m3: fields.required("heat_source_w_m3")?.within(-1e15, 1e15)?,
            },
            ConditionName::Adiabatic => ConditionKind::Adiabatic,
            ConditionName::VelocityInlet => ConditionKind::VelocityInlet {
                mean_velocity_m_s: fields.required("mean_velocity_m_s")?.within(1e-9, 100.)?,
                profile: fields.required("profile")?.choice(&[
                    ("uniform", crate::InletProfile::Uniform),
                    ("fully_developed", crate::InletProfile::FullyDeveloped),
                ])?,
            },
            ConditionName::PressureOutlet => ConditionKind::PressureOutlet {
                gauge_pressure_pa: fields.required("gauge_pressure_pa")?.within(-1e8, 1e8)?,
            },
            ConditionName::NoSlipWall => ConditionKind::NoSlipWall,
            ConditionName::SlipWall => ConditionKind::SlipWall,
            ConditionName::MovingWall => moving_wall(fields)?,
            ConditionName::RotatingWall => rotating_wall(fields)?,
        },
    )
}

fn moving_wall(fields: &mut Fields) -> Result<ConditionKind, CaseError> {
    Ok(ConditionKind::MovingWall {
        velocity_m_s: vector(fields.required("velocity_m_s")?, 100.)?,
    })
}

fn rotating_wall(fields: &mut Fields) -> Result<ConditionKind, CaseError> {
    Ok(ConditionKind::RotatingWall {
        origin_m: vector(fields.required("origin_m")?, 1e6)?,
        axis: nonzero_vector(fields.required("axis")?, 1e6)?,
        rad_s: fields.required("rad_s")?.within(-1e6, 1e6)?,
    })
}

pub(in crate::case) fn axes(value: Value) -> Result<[bool; 3], CaseError> {
    let mut axes = [false; 3];
    for value in nonempty(value)? {
        let field = value.path().to_owned();
        let axis = value.choice(&AXES)?;
        if std::mem::replace(&mut axes[axis], true) {
            return Err(CaseError::DuplicateField { field });
        }
    }
    Ok(axes)
}

fn components(value: Value) -> Result<[Option<f64>; 3], CaseError> {
    let field = value.path().to_owned();
    let wrong = || CaseError::WrongType {
        field: field.clone(),
        expected: "three entries, each a number or null, with at least one number",
    };
    let list = value
        .list()?
        .into_iter()
        .map(|item| {
            if item.is_null() {
                Ok(None)
            } else {
                item.within(-1e3, 1e3).map(Some)
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    <[Option<f64>; 3]>::try_from(list)
        .ok()
        .filter(|list| list.iter().any(Option::is_some))
        .ok_or_else(wrong)
}

#[derive(Clone, Copy)]
enum QuantityName {
    ContinuumIndex,
    JointUtilization,
    VoidGrowth,
    PerforatedPlateLimit,
    CylinderStrength,
    ModeI,
    NaturalFrequency,
    BucklingFactor,
    Displacement,
    Stress,
    PlasticStrain,
    Strain,
    CreepStrain,
    ReactionForce,
    ContactForce,
    ContactPressure,
    BoltForce,
    ResponseAmplitude,
    ResonanceFrequency,
    TransientDisplacement,
    TransientStress,
    RmsDisplacement,
    RmsStress,
    SpectrumDisplacement,
    SpectrumStress,
    CriticalSpeed,
    FatigueLifeCycles,
    FatigueDamage,
    FatigueSafetyFactor,
    Temperature,
    HeatFlow,
    VolumeFlow,
    PressureDrop,
    NusseltNumber,
}

fn output(value: Value) -> Result<Output, CaseError> {
    object(value, |fields| {
        Ok(Output {
            name: region(fields.required("name")?)?,
            step: optional(fields, "step", region)?,
            quantity: quantity(fields)?,
            relative_accuracy: fields.required("relative_accuracy")?.between(0., 1.)?,
            expected: optional(fields, "expected", |value| {
                object(value, |fields| {
                    let value = fields.required("value")?;
                    let field = value.path().to_owned();
                    let value = value.number()?;
                    if value == 0. {
                        return Err(CaseError::WrongType {
                            field,
                            expected: "a number other than zero, because the tolerance is relative",
                        });
                    }
                    Ok(Expected {
                        value,
                        relative_tolerance: fields
                            .required("relative_tolerance")?
                            .between(0., 1.)?,
                        source: sentence(fields.required("source")?)?,
                    })
                })
            })?,
        })
    })
}

fn quantity(fields: &mut Fields) -> Result<Quantity, CaseError> {
    let mode = |fields: &mut Fields| fields.required("mode")?.integer(1, MODES);
    let named = |fields: &mut Fields, name| region(fields.required(name)?);
    Ok(
        match fields.required("quantity")?.choice(&[
            ("natural_frequency", QuantityName::NaturalFrequency),
            ("buckling_factor", QuantityName::BucklingFactor),
            ("displacement", QuantityName::Displacement),
            ("stress", QuantityName::Stress),
            ("mode_i", QuantityName::ModeI),
            ("perforated_plate_limit", QuantityName::PerforatedPlateLimit),
            ("cylinder_strength", QuantityName::CylinderStrength),
            ("void_growth", QuantityName::VoidGrowth),
            ("continuum_index", QuantityName::ContinuumIndex),
            ("joint_utilization", QuantityName::JointUtilization),
            ("plastic_strain", QuantityName::PlasticStrain),
            ("strain", QuantityName::Strain),
            ("creep_strain", QuantityName::CreepStrain),
            ("reaction_force", QuantityName::ReactionForce),
            ("contact_force", QuantityName::ContactForce),
            ("contact_pressure", QuantityName::ContactPressure),
            ("bolt_force", QuantityName::BoltForce),
            ("response_amplitude", QuantityName::ResponseAmplitude),
            ("resonance_frequency", QuantityName::ResonanceFrequency),
            (
                "transient_displacement",
                QuantityName::TransientDisplacement,
            ),
            ("transient_stress", QuantityName::TransientStress),
            ("rms_displacement", QuantityName::RmsDisplacement),
            ("rms_stress", QuantityName::RmsStress),
            ("spectrum_displacement", QuantityName::SpectrumDisplacement),
            ("spectrum_stress", QuantityName::SpectrumStress),
            ("critical_speed", QuantityName::CriticalSpeed),
            ("fatigue_life_cycles", QuantityName::FatigueLifeCycles),
            ("fatigue_damage", QuantityName::FatigueDamage),
            ("fatigue_safety_factor", QuantityName::FatigueSafetyFactor),
            ("temperature", QuantityName::Temperature),
            ("heat_flow", QuantityName::HeatFlow),
            ("volume_flow", QuantityName::VolumeFlow),
            ("pressure_drop", QuantityName::PressureDrop),
            ("nusselt_number", QuantityName::NusseltNumber),
        ])? {
            QuantityName::NaturalFrequency => Quantity::NaturalFrequency {
                mode: mode(fields)?,
            },
            QuantityName::BucklingFactor => Quantity::BucklingFactor {
                mode: mode(fields)?,
            },
            QuantityName::Displacement => Quantity::Displacement {
                place: place(fields)?,
                component: vector_component(fields)?,
            },
            QuantityName::ContinuumIndex => Quantity::ContinuumIndex {
                place: place(fields)?,
                law: object(fields.required("law")?, |law| {
                    let kind = law.required("criterion")?.choice(&[
                        ("concrete", 0),
                        ("soil", 1),
                        ("porous", 2),
                    ])?;
                    if kind == 0 {
                        return Ok(ContinuumLaw::Concrete {
                            tension_pa: law.required("tension_pa")?.between(1., 1e13)?,
                            compression_pa: law.required("compression_pa")?.between(1., 1e13)?,
                        });
                    }
                    let cohesion_pa = law.required("cohesion_pa")?.between(1., 1e13)?;
                    let friction_deg = law.required("friction_deg")?.between(0., 75.)?;
                    if kind == 1 {
                        Ok(ContinuumLaw::Soil {
                            cohesion_pa,
                            friction_deg,
                        })
                    } else {
                        Ok(ContinuumLaw::Porous {
                            cohesion_pa,
                            friction_deg,
                            biot: law.required("biot")?.between(0., 1.)?,
                            pore_pressure_pa: law
                                .required("pore_pressure_pa")?
                                .between(0., 1e13)?,
                        })
                    }
                })?,
            },
            QuantityName::JointUtilization => Quantity::JointUtilization {
                face: region(fields.required("face")?)?,
                law: object(fields.required("law")?, |law| {
                    let joint = law.required("joint")?.choice(&[
                        ("weld", 0),
                        ("adhesive", 1),
                        ("gasket", 2),
                    ])?;
                    let mut pressure = |key: &'static str| law.required(key)?.between(1., 1e13);
                    Ok(match joint {
                        0 => JointCriterion::Weld {
                            allowable_pa: pressure("allowable_pa")?,
                        },
                        1 => JointCriterion::Adhesive {
                            peel_strength_pa: pressure("peel_strength_pa")?,
                            shear_strength_pa: pressure("shear_strength_pa")?,
                        },
                        _ => JointCriterion::Gasket {
                            minimum_pa: pressure("minimum_pa")?,
                            maximum_pa: pressure("maximum_pa")?,
                        },
                    })
                })?,
            },
            QuantityName::VoidGrowth => Quantity::VoidGrowth {
                place: place(fields)?,
                critical_radius_ratio: fields
                    .required("critical_radius_ratio")?
                    .between(1.000001, 1e6)?,
            },
            QuantityName::PerforatedPlateLimit => {
                return Err(CaseError::UnsupportedAnalysis("a perforated plate collapse or shakedown bound. Supply a net-section mechanism and a statically admissible residual field for the actual hole and restraints. The radial cylinder formula has no such field for a flat plate".into()));
            }
            QuantityName::CylinderStrength => Quantity::CylinderStrength {
                bore: region(fields.required("bore")?)?,
                outside: region(fields.required("outside")?)?,
                shakedown: fields.required("shakedown")?.flag()?,
            },
            QuantityName::ModeI => Quantity::ModeI {
                upper_face: region(fields.required("upper_face")?)?,
                lower_face: region(fields.required("lower_face")?)?,
                tip_m: vector(fields.required("tip_m")?, 1e6)?,
                distance_m: fields.required("distance_m")?.between(1e-12, 1e6)?,
                plane_strain: fields.required("plane_strain")?.flag()?,
                release_rate: fields.required("release_rate")?.flag()?,
            },
            QuantityName::Stress => Quantity::Stress {
                place: place(fields)?,
                component: fields.required("component")?.choice(&[
                    ("xx", StressComponent::Xx),
                    ("yy", StressComponent::Yy),
                    ("zz", StressComponent::Zz),
                    ("xy", StressComponent::Xy),
                    ("yz", StressComponent::Yz),
                    ("zx", StressComponent::Zx),
                    ("von_mises", StressComponent::VonMises),
                ])?,
            },
            QuantityName::PlasticStrain => Quantity::PlasticStrain {
                place: place(fields)?,
            },
            QuantityName::Strain => Quantity::Strain {
                place: place(fields)?,
                component: fields.required("component")?.choice(&[
                    ("xx", StressComponent::Xx),
                    ("yy", StressComponent::Yy),
                    ("zz", StressComponent::Zz),
                    ("xy", StressComponent::Xy),
                    ("yz", StressComponent::Yz),
                    ("zx", StressComponent::Zx),
                    ("von_mises", StressComponent::VonMises),
                ])?,
            },
            QuantityName::CreepStrain => Quantity::CreepStrain {
                place: place(fields)?,
            },
            QuantityName::ReactionForce => Quantity::ReactionForce {
                region: named(fields, "region")?,
                component: vector_component(fields)?,
            },
            QuantityName::ContactForce => Quantity::ContactForce {
                contact: named(fields, "contact")?,
                component: vector_component(fields)?,
            },
            QuantityName::ContactPressure => Quantity::ContactPressure {
                place: place(fields)?,
            },
            QuantityName::BoltForce => Quantity::BoltForce {
                bolt: named(fields, "bolt")?,
            },
            QuantityName::ResponseAmplitude => Quantity::ResponseAmplitude {
                place: place(fields)?,
                component: vector_component(fields)?,
                frequency_hz: optional(fields, "frequency_hz", |v| v.within(1e-6, 1e9))?,
            },
            QuantityName::ResonanceFrequency => Quantity::ResonanceFrequency {
                place: place(fields)?,
                component: vector_component(fields)?,
            },
            QuantityName::TransientDisplacement => Quantity::TransientDisplacement {
                place: place(fields)?,
                component: vector_component(fields)?,
                time_s: optional(fields, "time_s", |v| v.within(0., 1e10))?,
            },
            QuantityName::TransientStress => Quantity::TransientStress {
                place: place(fields)?,
                component: stress_component(fields)?,
                time_s: optional(fields, "time_s", |v| v.within(0., 1e10))?,
            },
            QuantityName::RmsDisplacement => Quantity::RmsDisplacement {
                place: place(fields)?,
                component: vector_component(fields)?,
                sigma: optional(fields, "sigma", |v| v.integer(1, 3))?,
            },
            QuantityName::RmsStress => Quantity::RmsStress {
                place: place(fields)?,
                component: stress_component(fields)?,
                sigma: optional(fields, "sigma", |v| v.integer(1, 3))?,
            },
            QuantityName::SpectrumDisplacement => Quantity::SpectrumDisplacement {
                place: place(fields)?,
                component: vector_component(fields)?,
            },
            QuantityName::SpectrumStress => Quantity::SpectrumStress {
                place: place(fields)?,
                component: stress_component(fields)?,
            },
            QuantityName::CriticalSpeed => Quantity::CriticalSpeed {
                mode: mode(fields)?,
            },
            QuantityName::FatigueLifeCycles => Quantity::FatigueLifeCycles {
                place: optional_place(fields)?,
            },
            QuantityName::FatigueDamage => Quantity::FatigueDamage {
                place: optional_place(fields)?,
            },
            QuantityName::FatigueSafetyFactor => Quantity::FatigueSafetyFactor {
                place: optional_place(fields)?,
            },
            QuantityName::Temperature => Quantity::Temperature {
                place: place(fields)?,
                time_s: optional(fields, "time_s", |v| v.within(0., 1e10))?,
            },
            QuantityName::HeatFlow => Quantity::HeatFlow {
                region: named(fields, "region")?,
                direction: optional(fields, "direction", |value| {
                    value.choice(&[
                        ("inward", HeatFlowDirection::Inward),
                        ("outward", HeatFlowDirection::Outward),
                    ])
                })?,
                symmetry_copies: optional(fields, "symmetry_copies", |value| {
                    value.integer(1, 4096)
                })?,
                per_area: optional(fields, "per_area", Value::flag)?,
                time_s: optional(fields, "time_s", |value| value.within(0., 1e10))?,
            },
            QuantityName::VolumeFlow => Quantity::VolumeFlow {
                region: named(fields, "region")?,
            },
            QuantityName::PressureDrop => Quantity::PressureDrop {
                from: named(fields, "from")?,
                to: named(fields, "to")?,
            },
            QuantityName::NusseltNumber => Quantity::NusseltNumber {
                region: named(fields, "region")?,
                length_m: fields
                    .required("length_m")?
                    .within(LENGTH_M.0, LENGTH_M.1)?,
                temperature_difference_k: fields
                    .required("temperature_difference_k")?
                    .within(1e-9, 1e5)?,
            },
        },
    )
}

fn vector_component(fields: &mut Fields) -> Result<VectorComponent, CaseError> {
    fields.required("component")?.choice(&[
        ("x", VectorComponent::X),
        ("y", VectorComponent::Y),
        ("z", VectorComponent::Z),
        ("magnitude", VectorComponent::Magnitude),
    ])
}

fn stress_component(fields: &mut Fields) -> Result<StressComponent, CaseError> {
    fields.required("component")?.choice(&[
        ("xx", StressComponent::Xx),
        ("yy", StressComponent::Yy),
        ("zz", StressComponent::Zz),
        ("xy", StressComponent::Xy),
        ("yz", StressComponent::Yz),
        ("zx", StressComponent::Zx),
        ("von_mises", StressComponent::VonMises),
    ])
}

fn optional_place(fields: &mut Fields) -> Result<Option<Place>, CaseError> {
    if let Some(point) = fields.optional("point_m") {
        return Ok(Some(Place::Point {
            point_m: vector(point, 1e6)?,
        }));
    }
    if let Some(name) = fields.optional("region") {
        return Ok(Some(Place::Region {
            region: region(name)?,
            statistic: fields.required("statistic")?.choice(&[
                ("mean", Statistic::Mean),
                ("minimum", Statistic::Minimum),
                ("maximum", Statistic::Maximum),
            ])?,
        }));
    }
    Ok(None)
}

fn place(fields: &mut Fields) -> Result<Place, CaseError> {
    if let Some(point) = fields.optional("point_m") {
        return Ok(Place::Point {
            point_m: vector(point, 1e6)?,
        });
    }
    Ok(Place::Region {
        region: region(fields.required("region")?)?,
        statistic: fields.required("statistic")?.choice(&[
            ("mean", Statistic::Mean),
            ("minimum", Statistic::Minimum),
            ("maximum", Statistic::Maximum),
        ])?,
    })
}

fn engine(value: Value) -> Result<EngineSettings, CaseError> {
    object(value, |fields| {
        Ok(EngineSettings {
            calculix: optional(fields, "calculix", |value| {
                object(value, |fields| {
                    Ok(CalculixSettings {
                        equation_solver: fields.required("equation_solver")?.choice(&[
                            ("direct", EquationSolver::Direct),
                            ("iterative", EquationSolver::Iterative),
                        ])?,
                    })
                })
            })?,
            open_foam: optional(fields, "open_foam", |value| {
                object(value, |fields| {
                    Ok(OpenFoamSettings {
                        iterations: fields.required("iterations")?.integer(1, 100_000)?,
                        non_orthogonal_correctors: fields
                            .required("non_orthogonal_correctors")?
                            .integer(0, 5)?,
                        pressure_relaxation: fields
                            .required("pressure_relaxation")?
                            .within(0.05, 1.)?,
                        velocity_relaxation: fields
                            .required("velocity_relaxation")?
                            .within(0.05, 1.)?,
                    })
                })
            })?,
        })
    })
}

fn section(value: Value) -> Result<Section, CaseError> {
    object(value, |fields| {
        let dimension = |item: Value| item.within(1e-12, 1e6);
        let kind = fields.required("kind")?;
        let field = kind.path().to_owned();
        Ok(match kind.text()?.as_str() {
            "shell" => Section::Shell {
                thickness_m: dimension(fields.required("thickness_m")?)?,
                offset: optional(fields, "offset", |v| v.within(-0.5, 0.5))?.unwrap_or_default(),
            },
            "membrane" => Section::Membrane {
                thickness_m: dimension(fields.required("thickness_m")?)?,
            },
            "beam" => Section::Beam {
                size_m: numbers(
                    fields.required("size_m")?,
                    "two positive section dimensions in metres",
                    dimension,
                )?,
                direction: nonzero_vector(fields.required("direction")?, 1e6)?,
            },
            "truss" => Section::Truss {
                area_m2: fields.required("area_m2")?.within(1e-24, 1e12)?,
            },
            _ => {
                return Err(CaseError::WrongType {
                    field,
                    expected: "shell, membrane, beam or truss",
                });
            }
        })
    })
}

fn ply(value: Value) -> Result<crate::Ply, CaseError> {
    object(value, |fields| {
        let strength = |v: Value| v.within(1., 1e15);
        Ok(crate::Ply {
            thickness_m: fields.required("thickness_m")?.within(1e-12, 1e4)?,
            angle_deg: fields.required("angle_deg")?.within(-360., 360.)?,
            e1_pa: strength(fields.required("e1_pa")?)?,
            e2_pa: strength(fields.required("e2_pa")?)?,
            g12_pa: strength(fields.required("g12_pa")?)?,
            nu12: fields.required("nu12")?.within(-1., 1.)?,
            xt_pa: strength(fields.required("xt_pa")?)?,
            xc_pa: strength(fields.required("xc_pa")?)?,
            yt_pa: strength(fields.required("yt_pa")?)?,
            yc_pa: strength(fields.required("yc_pa")?)?,
            shear_pa: strength(fields.required("shear_pa")?)?,
            interaction: fields
                .required("interaction")?
                .within(-0.999999, 0.999999)?,
        })
    })
}
