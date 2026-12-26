use super::parse::{TABLE_ROWS, nonzero_vector, object, optional, some, temperature};
use crate::{
    CaseError,
    case::{
        document::region,
        reader::{Fields, Value},
    },
    general::RegionName,
};
use serde::Serialize;

const USER_CODE_MAX_BYTES: usize = 65_536;
const MAX_HYPER_TERMS: usize = 3;
const MAX_PRONY_TERMS: usize = 16;
const MAX_USER_CONSTANTS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ElasticTemperaturePoint {
    pub temperature_k: f64,
    pub young_modulus_pa: f64,
    pub poisson_ratio: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct OrthotropicElastic {
    pub e1_pa: f64,
    pub e2_pa: f64,
    pub e3_pa: f64,
    pub nu12: f64,
    pub nu13: f64,
    pub nu23: f64,
    pub g12_pa: f64,
    pub g13_pa: f64,
    pub g23_pa: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AnisotropicElastic {
    pub stiffness_pa: [f64; 21],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MaterialOrientation {
    pub axis_1: [f64; 3],
    pub axis_2: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "law", rename_all = "snake_case")]
pub enum CreepLaw {
    Norton {
        coefficient_a: f64,
        stress_exponent_n: f64,
        time_exponent_m: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "law", rename_all = "snake_case")]
pub enum RateDependentLaw {
    PowerLaw { multiplier_d: f64, exponent_p: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "model", rename_all = "snake_case")]
pub enum HyperelasticLaw {
    NeoHooke {
        c10_pa: f64,
        d1_per_pa: f64,
    },
    MooneyRivlin {
        c10_pa: f64,
        c01_pa: f64,
        d1_per_pa: f64,
    },
    Yeoh {
        c10_pa: f64,
        c20_pa: f64,
        c30_pa: f64,
        d1_per_pa: f64,
        d2_per_pa: f64,
        d3_per_pa: f64,
    },
    Ogden {
        terms: Vec<OgdenTerm>,
    },
    ArrudaBoyce {
        mu_pa: f64,
        lambda_m: f64,
        d_per_pa: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct OgdenTerm {
    pub mu_pa: f64,
    pub alpha: f64,
    pub d_per_pa: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HyperfoamLaw {
    pub terms: Vec<HyperfoamTerm>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct HyperfoamTerm {
    pub mu_pa: f64,
    pub alpha: f64,
    pub beta: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViscoelasticLaw {
    pub prony: Vec<PronyTerm>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PronyTerm {
    pub shear_ratio_g: f64,
    pub bulk_ratio_k: f64,
    pub relaxation_time_s: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UserMaterialLaw {
    pub name: RegionName,
    #[serde(flatten)]
    pub source: UserLawSource,
    pub constants: Vec<f64>,
    pub state_variables: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "interface", rename_all = "snake_case")]
pub enum UserLawSource {
    CalculixUmat { code: String },
    Mfront { code: String },
}

impl OrthotropicElastic {
    pub fn is_positive_definite(&self) -> bool {
        if self.e1_pa <= 0.
            || self.e2_pa <= 0.
            || self.e3_pa <= 0.
            || self.g12_pa <= 0.
            || self.g13_pa <= 0.
            || self.g23_pa <= 0.
        {
            return false;
        }
        let nu21 = self.nu12 * self.e2_pa / self.e1_pa;
        let nu31 = self.nu13 * self.e3_pa / self.e1_pa;
        let nu32 = self.nu23 * self.e3_pa / self.e2_pa;
        let p12 = 1. - self.nu12 * nu21;
        let p23 = 1. - self.nu23 * nu32;
        let p13 = 1. - self.nu13 * nu31;
        let det = 1.
            - self.nu12 * nu21
            - self.nu23 * nu32
            - self.nu13 * nu31
            - 2. * nu21 * nu32 * self.nu13;
        p12 > 0. && p23 > 0. && p13 > 0. && det > 0.
    }

    pub fn reference_modulus_pa(&self) -> f64 {
        self.e1_pa.max(self.e2_pa).max(self.e3_pa)
    }

    pub fn max_poisson_ratio(&self) -> f64 {
        self.nu12.abs().max(self.nu13.abs()).max(self.nu23.abs())
    }
}

impl AnisotropicElastic {
    pub fn matrix(&self) -> [[f64; 6]; 6] {
        let d = self.stiffness_pa;
        [
            [d[0], d[1], d[3], d[6], d[10], d[15]],
            [d[1], d[2], d[4], d[7], d[11], d[16]],
            [d[3], d[4], d[5], d[8], d[12], d[17]],
            [d[6], d[7], d[8], d[9], d[13], d[18]],
            [d[10], d[11], d[12], d[13], d[14], d[19]],
            [d[15], d[16], d[17], d[18], d[19], d[20]],
        ]
    }

    pub fn is_positive_definite(&self) -> bool {
        let a = self.matrix();
        let mut l = [[0.; 6]; 6];
        for i in 0..6 {
            for j in 0..=i {
                let sum = a[i][j]
                    - l[i][..j]
                        .iter()
                        .zip(&l[j][..j])
                        .map(|(x, y)| x * y)
                        .sum::<f64>();
                if i == j {
                    if !sum.is_finite() || sum <= 0. {
                        return false;
                    }
                    l[i][j] = sum.sqrt();
                } else {
                    l[i][j] = sum / l[j][j];
                }
            }
        }
        true
    }

    pub fn reference_modulus_pa(&self) -> f64 {
        let a = self.matrix();
        (0..6).map(|i| a[i][i]).fold(0., f64::max)
    }
}

impl HyperelasticLaw {
    pub fn initial_shear_modulus_pa(&self) -> f64 {
        match self {
            Self::NeoHooke { c10_pa, .. } => 2. * c10_pa,
            Self::MooneyRivlin { c10_pa, c01_pa, .. } => 2. * (c10_pa + c01_pa),
            Self::Yeoh { c10_pa, .. } => 2. * c10_pa,
            Self::Ogden { terms } => terms.iter().map(|t| t.mu_pa).sum(),
            Self::ArrudaBoyce {
                mu_pa, lambda_m, ..
            } => {
                let lm2 = lambda_m * lambda_m;
                mu_pa * (1. + 3. / (5. * lm2) + 99. / (175. * lm2 * lm2))
            }
        }
    }

    pub fn initial_bulk_modulus_pa(&self) -> Option<f64> {
        let d1 = match self {
            Self::NeoHooke { d1_per_pa, .. }
            | Self::MooneyRivlin { d1_per_pa, .. }
            | Self::Yeoh { d1_per_pa, .. } => *d1_per_pa,
            Self::Ogden { terms } => terms.first().map(|t| t.d_per_pa).unwrap_or(0.),
            Self::ArrudaBoyce { d_per_pa, .. } => *d_per_pa,
        };
        (d1 > 0.).then_some(2. / d1)
    }

    pub fn is_nearly_incompressible(&self) -> bool {
        let mu = self.initial_shear_modulus_pa();
        match self.initial_bulk_modulus_pa() {
            None => true,
            Some(k) => mu > 0. && k / mu > 10.,
        }
    }
}

impl HyperfoamLaw {
    pub fn initial_shear_modulus_pa(&self) -> f64 {
        self.terms.iter().map(|t| t.mu_pa).sum()
    }
}

impl super::Material {
    pub fn reference_young_modulus_pa(&self) -> Option<f64> {
        if let Some(law) = self.elastic {
            return Some(law.young_modulus_pa);
        }
        if let Some(table) = &self.elastic_temperature {
            return table.first().map(|p| p.young_modulus_pa);
        }
        if let Some(law) = self.orthotropic {
            return Some(law.reference_modulus_pa());
        }
        if let Some(law) = self.anisotropic {
            return Some(law.reference_modulus_pa());
        }
        if let Some(law) = &self.hyperelastic {
            return Some(3. * law.initial_shear_modulus_pa());
        }
        if let Some(law) = &self.hyperfoam {
            return Some(2.5 * law.initial_shear_modulus_pa());
        }
        if let Some(law) = &self.user_law {
            return law
                .constants
                .first()
                .copied()
                .filter(|v| *v > 0.)
                .or(Some(1e9));
        }
        None
    }

    pub fn reference_poisson_ratio(&self) -> Option<f64> {
        if let Some(law) = self.elastic {
            return Some(law.poisson_ratio);
        }
        if let Some(table) = &self.elastic_temperature {
            return table.first().map(|p| p.poisson_ratio);
        }
        if let Some(law) = self.orthotropic {
            return Some(law.max_poisson_ratio());
        }
        if self.anisotropic.is_some() || self.user_law.is_some() {
            return Some(0.3);
        }
        if let Some(law) = &self.hyperelastic {
            return Some(if law.is_nearly_incompressible() {
                0.49
            } else {
                0.4
            });
        }
        if self.hyperfoam.is_some() {
            return Some(0.25);
        }
        None
    }
}

pub(super) fn parse_elastic_temperature(
    value: Value,
) -> Result<Vec<ElasticTemperaturePoint>, CaseError> {
    let field = value.path().to_owned();
    let curve = some(value, TABLE_ROWS, |item| {
        object(item, |fields| {
            Ok(ElasticTemperaturePoint {
                temperature_k: temperature(fields.required("temperature_k")?)?,
                young_modulus_pa: fields.required("young_modulus_pa")?.within(1e3, 2e12)?,
                poisson_ratio: fields.required("poisson_ratio")?.between(-1., 0.5)?,
            })
        })
    })?;
    if curve.len() < 2
        || curve
            .windows(2)
            .any(|pair| pair[1].temperature_k <= pair[0].temperature_k)
    {
        return Err(CaseError::WrongType {
            field,
            expected: "at least two elastic temperature points with strictly rising temperatures",
        });
    }
    Ok(curve)
}

pub(super) fn parse_orthotropic(value: Value) -> Result<OrthotropicElastic, CaseError> {
    let field = value.path().to_owned();
    let law = object(value, |fields| {
        Ok(OrthotropicElastic {
            e1_pa: fields.required("e1_pa")?.within(1e3, 2e12)?,
            e2_pa: fields.required("e2_pa")?.within(1e3, 2e12)?,
            e3_pa: fields.required("e3_pa")?.within(1e3, 2e12)?,
            nu12: fields.required("nu12")?.between(-2., 2.)?,
            nu13: fields.required("nu13")?.between(-2., 2.)?,
            nu23: fields.required("nu23")?.between(-2., 2.)?,
            g12_pa: fields.required("g12_pa")?.within(1e3, 2e12)?,
            g13_pa: fields.required("g13_pa")?.within(1e3, 2e12)?,
            g23_pa: fields.required("g23_pa")?.within(1e3, 2e12)?,
        })
    })?;
    if !law.is_positive_definite() {
        return Err(CaseError::WrongType {
            field,
            expected: "thermodynamically admissible orthotropic constants whose compliance matrix is positive definite",
        });
    }
    Ok(law)
}

pub(super) fn parse_anisotropic(value: Value) -> Result<AnisotropicElastic, CaseError> {
    let field = value.path().to_owned();
    let law = object(value, |fields| {
        let entry = fields.required("stiffness_pa")?;
        let entry_field = entry.path().to_owned();
        let list = entry
            .list()?
            .into_iter()
            .map(|item| item.within(-2e12, 2e12))
            .collect::<Result<Vec<_>, _>>()?;
        let stiffness_pa: [f64; 21] = list.try_into().map_err(|_| CaseError::WrongType {
            field: entry_field,
            expected: "21 elastic stiffness entries in symmetric Voigt order",
        })?;
        Ok(AnisotropicElastic { stiffness_pa })
    })?;
    if !law.is_positive_definite() {
        return Err(CaseError::WrongType {
            field,
            expected: "a symmetric positive-definite 6x6 anisotropic stiffness matrix",
        });
    }
    Ok(law)
}

pub(super) fn parse_orientation(value: Value) -> Result<MaterialOrientation, CaseError> {
    let field = value.path().to_owned();
    let ori = object(value, |fields| {
        Ok(MaterialOrientation {
            axis_1: nonzero_vector(fields.required("axis_1")?, 1e6)?,
            axis_2: nonzero_vector(fields.required("axis_2")?, 1e6)?,
        })
    })?;
    let cross = [
        ori.axis_1[1] * ori.axis_2[2] - ori.axis_1[2] * ori.axis_2[1],
        ori.axis_1[2] * ori.axis_2[0] - ori.axis_1[0] * ori.axis_2[2],
        ori.axis_1[0] * ori.axis_2[1] - ori.axis_1[1] * ori.axis_2[0],
    ];
    let n1 = (ori.axis_1[0].powi(2) + ori.axis_1[1].powi(2) + ori.axis_1[2].powi(2)).sqrt();
    let n2 = (ori.axis_2[0].powi(2) + ori.axis_2[1].powi(2) + ori.axis_2[2].powi(2)).sqrt();
    let nc = (cross[0].powi(2) + cross[1].powi(2) + cross[2].powi(2)).sqrt();
    if nc <= 1e-6 * n1 * n2 {
        return Err(CaseError::WrongType {
            field,
            expected: "two non-collinear direction vectors axis_1 and axis_2",
        });
    }
    Ok(ori)
}

pub(super) fn parse_creep(value: Value) -> Result<CreepLaw, CaseError> {
    object(value, |fields| {
        fields.required("law")?.choice(&[("norton", ())])?;
        let coefficient_a = fields.required("coefficient_a")?.between(0., 1.)?;
        let stress_exponent_n = fields.required("stress_exponent_n")?.within(0.1, 30.)?;
        let time_exponent_m = fields.required("time_exponent_m")?.between(-1., 1e-12)?;
        if time_exponent_m > 0. {
            return Err(CaseError::OutOfRange {
                field: "time_exponent_m".into(),
                value: time_exponent_m,
                range: "greater than -1 and at most 0".into(),
            });
        }
        Ok(CreepLaw::Norton {
            coefficient_a,
            stress_exponent_n,
            time_exponent_m,
        })
    })
}

pub(super) fn parse_rate_dependent(value: Value) -> Result<RateDependentLaw, CaseError> {
    object(value, |fields| {
        fields.required("law")?.choice(&[("power_law", ())])?;
        Ok(RateDependentLaw::PowerLaw {
            multiplier_d: fields.required("multiplier_d")?.between(0., 1e12)?,
            exponent_p: fields.required("exponent_p")?.within(0.1, 50.)?,
        })
    })
}

#[derive(Clone, Copy)]
enum HyperModelName {
    NeoHooke,
    MooneyRivlin,
    Yeoh,
    Ogden,
    ArrudaBoyce,
}

pub(super) fn parse_hyperelastic(value: Value) -> Result<HyperelasticLaw, CaseError> {
    let field = value.path().to_owned();
    let law = object(value, |fields| {
        let model = fields.required("model")?.choice(&[
            ("neo_hooke", HyperModelName::NeoHooke),
            ("mooney_rivlin", HyperModelName::MooneyRivlin),
            ("yeoh", HyperModelName::Yeoh),
            ("ogden", HyperModelName::Ogden),
            ("arruda_boyce", HyperModelName::ArrudaBoyce),
        ])?;
        Ok(match model {
            HyperModelName::NeoHooke => HyperelasticLaw::NeoHooke {
                c10_pa: fields.required("c10_pa")?.between(0., 1e11)?,
                d1_per_pa: fields.required("d1_per_pa")?.within(0., 1.)?,
            },
            HyperModelName::MooneyRivlin => HyperelasticLaw::MooneyRivlin {
                c10_pa: fields.required("c10_pa")?.within(-1e11, 1e11)?,
                c01_pa: fields.required("c01_pa")?.within(-1e11, 1e11)?,
                d1_per_pa: fields.required("d1_per_pa")?.within(0., 1.)?,
            },
            HyperModelName::Yeoh => HyperelasticLaw::Yeoh {
                c10_pa: fields.required("c10_pa")?.between(0., 1e11)?,
                c20_pa: fields.required("c20_pa")?.within(-1e11, 1e11)?,
                c30_pa: fields.required("c30_pa")?.within(-1e11, 1e11)?,
                d1_per_pa: fields.required("d1_per_pa")?.within(0., 1.)?,
                d2_per_pa: optional(fields, "d2_per_pa", |v| v.within(0., 1.))?.unwrap_or(0.),
                d3_per_pa: optional(fields, "d3_per_pa", |v| v.within(0., 1.))?.unwrap_or(0.),
            },
            HyperModelName::Ogden => HyperelasticLaw::Ogden {
                terms: some(fields.required("terms")?, MAX_HYPER_TERMS, |item| {
                    object(item, |f| {
                        Ok(OgdenTerm {
                            mu_pa: f.required("mu_pa")?.within(-1e11, 1e11)?,
                            alpha: f.required("alpha")?.within(-50., 50.)?,
                            d_per_pa: f.required("d_per_pa")?.within(0., 1.)?,
                        })
                    })
                })?,
            },
            HyperModelName::ArrudaBoyce => HyperelasticLaw::ArrudaBoyce {
                mu_pa: fields.required("mu_pa")?.between(0., 1e11)?,
                lambda_m: fields.required("lambda_m")?.between(1., 100.)?,
                d_per_pa: fields.required("d_per_pa")?.within(0., 1.)?,
            },
        })
    })?;
    if law.initial_shear_modulus_pa() <= 0. {
        return Err(CaseError::WrongType {
            field,
            expected: "a hyperelastic law with positive initial shear modulus",
        });
    }
    Ok(law)
}

pub(super) fn parse_hyperfoam(value: Value) -> Result<HyperfoamLaw, CaseError> {
    let field = value.path().to_owned();
    let law = object(value, |fields| {
        Ok(HyperfoamLaw {
            terms: some(fields.required("terms")?, MAX_HYPER_TERMS, |item| {
                object(item, |f| {
                    Ok(HyperfoamTerm {
                        mu_pa: f.required("mu_pa")?.within(-1e11, 1e11)?,
                        alpha: f.required("alpha")?.within(-50., 50.)?,
                        beta: {
                            let entry = f.required("beta")?;
                            let entry_field = entry.path().to_owned();
                            let value = entry.within(-1. / 3., 100.)?;
                            if value <= -1. / 3. {
                                return Err(CaseError::OutOfRange {
                                    field: entry_field,
                                    value,
                                    range: "greater than -1/3 and at most 100".into(),
                                });
                            }
                            value
                        },
                    })
                })
            })?,
        })
    })?;
    if law.initial_shear_modulus_pa() <= 0. {
        return Err(CaseError::WrongType {
            field,
            expected: "a hyperfoam law with positive initial shear modulus",
        });
    }
    Ok(law)
}

pub(super) fn parse_viscoelastic(value: Value) -> Result<ViscoelasticLaw, CaseError> {
    let field = value.path().to_owned();
    let law = object(value, |fields| {
        Ok(ViscoelasticLaw {
            prony: some(fields.required("prony")?, MAX_PRONY_TERMS, |item| {
                object(item, |f| {
                    Ok(PronyTerm {
                        shear_ratio_g: f.required("shear_ratio_g")?.within(0., 0.9999)?,
                        bulk_ratio_k: optional(f, "bulk_ratio_k", |v| v.within(0., 0.9999))?
                            .unwrap_or(0.),
                        relaxation_time_s: f.required("relaxation_time_s")?.between(0., 1e10)?,
                    })
                })
            })?,
        })
    })?;
    let sum_g: f64 = law.prony.iter().map(|t| t.shear_ratio_g).sum();
    let sum_k: f64 = law.prony.iter().map(|t| t.bulk_ratio_k).sum();
    if sum_g >= 1. || sum_k >= 1. || (sum_g == 0. && sum_k == 0.) {
        return Err(CaseError::WrongType {
            field,
            expected: "Prony terms with positive relaxation weight and sum strictly below 1",
        });
    }
    Ok(law)
}

#[derive(Clone, Copy)]
enum UserInterfaceName {
    CalculixUmat,
    Mfront,
}

pub(super) fn parse_user_law(value: Value) -> Result<UserMaterialLaw, CaseError> {
    object(value, |fields| {
        let name = region(fields.required("name")?)?;
        let interface = fields.required("interface")?.choice(&[
            ("calculix_umat", UserInterfaceName::CalculixUmat),
            ("mfront", UserInterfaceName::Mfront),
        ])?;
        let code_value = fields.required("code")?;
        let code_field = code_value.path().to_owned();
        let code = code_value.text()?;
        if code.trim().is_empty() || code.len() > USER_CODE_MAX_BYTES {
            return Err(CaseError::WrongType {
                field: code_field,
                expected: "nonempty user material source up to 64 KiB",
            });
        }
        let source = match interface {
            UserInterfaceName::CalculixUmat => UserLawSource::CalculixUmat { code },
            UserInterfaceName::Mfront => UserLawSource::Mfront { code },
        };
        let constants = some(fields.required("constants")?, MAX_USER_CONSTANTS, |v| {
            v.within(-1e15, 1e15)
        })?;
        let state_variables =
            optional(fields, "state_variables", |v| v.integer(0, 1024))?.unwrap_or(0);
        Ok(UserMaterialLaw {
            name,
            source,
            constants,
            state_variables,
        })
    })
}

pub(super) fn parse_optional_yield_curve(
    fields: &mut Fields,
    name: &'static str,
) -> Result<Option<Vec<super::YieldPoint>>, CaseError> {
    let Some(value) = fields.optional(name) else {
        return Ok(None);
    };
    let field = value.path().to_owned();
    let curve = some(value, TABLE_ROWS, |item| {
        object(item, |f| {
            Ok(super::YieldPoint {
                plastic_strain: f.required("plastic_strain")?.within(0., 10.)?,
                true_stress_pa: f.required("true_stress_pa")?.within(1., 1e11)?,
                temperature_k: optional(f, "temperature_k", temperature)?,
            })
        })
    })?;
    if curve[0].plastic_strain != 0. {
        return Err(CaseError::WrongType {
            field,
            expected: "a cyclic hardening curve starting at zero plastic strain",
        });
    }
    Ok(Some(curve))
}

#[cfg(test)]
mod tests {
    use crate::GeneralCase;
    use isogaze_verify::Capability;

    fn base_case(material_json: &str, body_extra: &str, step_json: &str) -> String {
        format!(
            r#"{{
  "version": 3,
  "intent": "Verify material law parsing and classification.",
  "materials": [{material_json}],
  "bodies": [{{"name": "part", "regions": ["part"], "material": "mat"{body_extra}}}],
  "steps": [{step_json}]
}}"#
        )
    }

    fn static_step(displacement: &str) -> &'static str {
        match displacement {
            "large" => {
                r#"{"name": "load", "analysis": "static", "displacement": "large", "conditions": [{"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]}, {"region": "tip", "condition": "surface_force", "force_n": [100.0, 0.0, 0.0]}]}"#
            }
            _ => {
                r#"{"name": "load", "analysis": "static", "displacement": "small", "conditions": [{"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]}, {"region": "tip", "condition": "surface_force", "force_n": [100.0, 0.0, 0.0]}]}"#
            }
        }
    }

    #[test]
    fn parses_all_new_material_laws_and_classifies_capabilities() {
        let ortho = base_case(
            r#"{"name": "mat", "orthotropic": {"e1_pa": 1.4e11, "e2_pa": 1.0e10, "e3_pa": 1.0e10, "nu12": 0.3, "nu13": 0.3, "nu23": 0.4, "g12_pa": 5.0e9, "g13_pa": 5.0e9, "g23_pa": 3.5e9}}"#,
            r#", "orientation": {"axis_1": [1.0, 1.0, 0.0], "axis_2": [-1.0, 1.0, 0.0]}"#,
            static_step("small"),
        );
        assert_eq!(
            GeneralCase::parse(ortho.as_bytes()).unwrap().capability(),
            Capability::OrthotropicThermalElasticity
        );

        let temp = base_case(
            r#"{"name": "mat", "elastic_temperature": [{"temperature_k": 293.0, "young_modulus_pa": 2.1e11, "poisson_ratio": 0.3}, {"temperature_k": 593.0, "young_modulus_pa": 1.8e11, "poisson_ratio": 0.31}]}"#,
            "",
            static_step("small"),
        );
        assert_eq!(
            GeneralCase::parse(temp.as_bytes()).unwrap().capability(),
            Capability::OrthotropicThermalElasticity
        );

        let creep = base_case(
            r#"{"name": "mat", "elastic": {"young_modulus_pa": 2.0e11, "poisson_ratio": 0.3}, "creep": {"law": "norton", "coefficient_a": 1e-24, "stress_exponent_n": 3.0, "time_exponent_m": 0.0}}"#,
            "",
            r#"{"name": "hold", "analysis": "visco", "displacement": "small", "duration_s": 100.0, "conditions": [{"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]}, {"region": "tip", "condition": "surface_force", "force_n": [100.0, 0.0, 0.0]}]}"#,
        );
        assert_eq!(
            GeneralCase::parse(creep.as_bytes()).unwrap().capability(),
            Capability::CreepAndRateDependence
        );

        let rubber = base_case(
            r#"{"name": "mat", "hyperelastic": {"model": "mooney_rivlin", "c10_pa": 4.0e5, "c01_pa": 1.0e5, "d1_per_pa": 1.0e-8}}"#,
            "",
            static_step("large"),
        );
        assert_eq!(
            GeneralCase::parse(rubber.as_bytes()).unwrap().capability(),
            Capability::RubberFoamViscoelastic
        );

        let combined = base_case(
            r#"{"name": "mat", "elastic": {"young_modulus_pa": 2.0e11, "poisson_ratio": 0.3}, "plastic": {"hardening": "combined", "curve": [{"plastic_strain": 0.0, "true_stress_pa": 2.5e8}, {"plastic_strain": 0.1, "true_stress_pa": 3.5e8}], "cyclic_hardening": [{"plastic_strain": 0.0, "true_stress_pa": 2.5e8}, {"plastic_strain": 0.1, "true_stress_pa": 3.0e8}]}}"#,
            "",
            static_step("small"),
        );
        assert_eq!(
            GeneralCase::parse(combined.as_bytes())
                .unwrap()
                .capability(),
            Capability::MetalPlasticity
        );

        let user = base_case(
            r#"{"name": "mat", "user_law": {"name": "neo_umat", "interface": "calculix_umat", "code": "subroutine umat()\nend\n", "constants": [2.0e11, 0.3], "state_variables": 0}}"#,
            "",
            static_step("small"),
        );
        assert_eq!(
            GeneralCase::parse(user.as_bytes()).unwrap().capability(),
            Capability::UserMaterialLaws
        );
    }

    #[test]
    fn refuses_invalid_material_laws_and_combinations() {
        let bad_ortho = base_case(
            r#"{"name": "mat", "orthotropic": {"e1_pa": 1.0e10, "e2_pa": 1.0e10, "e3_pa": 1.0e10, "nu12": 0.9, "nu13": 0.9, "nu23": 0.9, "g12_pa": 5.0e9, "g13_pa": 5.0e9, "g23_pa": 5.0e9}}"#,
            "",
            static_step("small"),
        );
        assert!(GeneralCase::parse(bad_ortho.as_bytes()).is_err());

        let small_rubber = base_case(
            r#"{"name": "mat", "hyperelastic": {"model": "neo_hooke", "c10_pa": 5.0e5, "d1_per_pa": 1.0e-8}}"#,
            "",
            static_step("small"),
        );
        assert!(GeneralCase::parse(small_rubber.as_bytes()).is_err());

        let bad_prony = base_case(
            r#"{"name": "mat", "elastic": {"young_modulus_pa": 1.0e9, "poisson_ratio": 0.3}, "viscoelastic": {"prony": [{"shear_ratio_g": 0.6, "relaxation_time_s": 1.0}, {"shear_ratio_g": 0.5, "relaxation_time_s": 10.0}]}}"#,
            "",
            static_step("small"),
        );
        assert!(GeneralCase::parse(bad_prony.as_bytes()).is_err());

        let missing_cyclic = base_case(
            r#"{"name": "mat", "elastic": {"young_modulus_pa": 2.0e11, "poisson_ratio": 0.3}, "plastic": {"hardening": "combined", "curve": [{"plastic_strain": 0.0, "true_stress_pa": 2.5e8}]}}"#,
            "",
            static_step("small"),
        );
        assert!(GeneralCase::parse(missing_cyclic.as_bytes()).is_err());

        let visco_elastic = base_case(
            r#"{"name": "mat", "elastic": {"young_modulus_pa": 2.0e11, "poisson_ratio": 0.3}}"#,
            "",
            r#"{"name": "hold", "analysis": "visco", "displacement": "small", "duration_s": 10.0, "conditions": [{"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]}, {"region": "tip", "condition": "surface_force", "force_n": [100.0, 0.0, 0.0]}]}"#,
        );
        assert!(GeneralCase::parse(visco_elastic.as_bytes()).is_err());

        for bad_beta in ["-0.49", "-0.3333333333333333"] {
            let bad_foam = base_case(
                &format!(
                    r#"{{"name": "mat", "hyperfoam": {{"terms": [{{"mu_pa": 5.0e5, "alpha": 2.0, "beta": {bad_beta}}}]}}}}"#
                ),
                "",
                static_step("large"),
            );
            assert!(GeneralCase::parse(bad_foam.as_bytes()).is_err());
        }

        let auxetic_foam = base_case(
            r#"{"name": "mat", "hyperfoam": {"terms": [{"mu_pa": 5.0e5, "alpha": 2.0, "beta": -0.3}]}}"#,
            "",
            static_step("large"),
        );
        assert_eq!(
            GeneralCase::parse(auxetic_foam.as_bytes())
                .unwrap()
                .capability(),
            Capability::RubberFoamViscoelastic
        );
    }
}
