mod check;
pub mod fit;
pub use crate::model_import as import_model;
mod library;
mod plausible;

use isogaze_core::project::sha256_bytes;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

pub use check::{MaterialCheckInput, check_general_case_materials, check_material_validity};
pub use fit::{
    CurveConvention, FitEvaluation, FitResult, FitTargetLaw, OutOfRangePolicy, TestDataset,
    TestMode, TestPoint, evaluate_fit_at, fit_test_data,
};
pub use import_model::{
    ImportFormat, ImportReport, ImportedModel, import_abaqus_inp, import_ansys_cdb,
    import_structure_file,
};
pub use library::{builtin_library, find_builtin};
pub use plausible::check_material_plausibility;

const MAX_MATERIAL_FILE_BYTES: u64 = 262_144;

#[derive(Debug, thiserror::Error)]
pub enum MaterialError {
    #[error("material record not found: {0}")]
    NotFound(String),
    #[error("material file exceeds {limit} bytes")]
    TooLarge { limit: u64 },
    #[error("invalid material record: {0}")]
    Invalid(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaterialKind {
    Solid,
    Fluid,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum MaterialRank {
    CustomerMeasured,
    Standard,
    SupplierSheet,
    Estimate,
}

impl MaterialRank {
    pub const ALL: [Self; 4] = [
        Self::CustomerMeasured,
        Self::Standard,
        Self::SupplierSheet,
        Self::Estimate,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::CustomerMeasured => "Measured by customer",
            Self::Standard => "Standard",
            Self::SupplierSheet => "Supplier sheet",
            Self::Estimate => "Estimate",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ValidRange {
    pub min: f64,
    pub max: f64,
    pub unit: String,
}

impl ValidRange {
    pub fn new(min: f64, max: f64, unit: impl Into<String>) -> Self {
        Self {
            min,
            max,
            unit: unit.into(),
        }
    }

    pub fn contains(&self, value: f64) -> bool {
        value.is_finite() && value >= self.min && value <= self.max
    }

    pub fn as_array(&self) -> [f64; 2] {
        [self.min, self.max]
    }

    fn validate(&self, field: &str) -> Result<(), MaterialError> {
        if !self.min.is_finite() || !self.max.is_finite() || self.min > self.max {
            return Err(MaterialError::Invalid(format!(
                "{field} range must have finite bounds with min <= max"
            )));
        }
        if self.unit.trim().is_empty() {
            return Err(MaterialError::Invalid(format!(
                "{field} range must name a unit"
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ValueProvenance {
    pub source: String,
    pub license: String,
    pub condition: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness_range_m: Option<ValidRange>,
    pub temperature_range_k: ValidRange,
    pub scatter: String,
    pub rank: MaterialRank,
}

impl ValueProvenance {
    fn validate(&self, field: &str) -> Result<(), MaterialError> {
        if self.source.trim().is_empty() {
            return Err(MaterialError::Invalid(format!("{field} requires a source")));
        }
        if self.license.trim().is_empty() {
            return Err(MaterialError::Invalid(format!(
                "{field} requires a license"
            )));
        }
        if self.condition.trim().is_empty() {
            return Err(MaterialError::Invalid(format!(
                "{field} requires a condition"
            )));
        }
        if self.scatter.trim().is_empty() {
            return Err(MaterialError::Invalid(format!(
                "{field} requires scatter information"
            )));
        }
        self.temperature_range_k
            .validate(&format!("{field}.temperature_range_k"))?;
        if let Some(thickness) = &self.thickness_range_m {
            thickness.validate(&format!("{field}.thickness_range_m"))?;
            if thickness.min < 0.0 {
                return Err(MaterialError::Invalid(format!(
                    "{field}.thickness_range_m must be non-negative"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MaterialValue {
    pub value: f64,
    pub unit: String,
    pub is_lower_bound: bool,
    pub valid_range: ValidRange,
    pub provenance: ValueProvenance,
}

impl MaterialValue {
    fn validate(&self, key: &str) -> Result<(), MaterialError> {
        if !self.value.is_finite() {
            return Err(MaterialError::Invalid(format!(
                "property {key} value must be finite"
            )));
        }
        if self.unit.trim().is_empty() {
            return Err(MaterialError::Invalid(format!(
                "property {key} must name a unit"
            )));
        }
        self.valid_range.validate(&format!("{key}.valid_range"))?;
        self.provenance.validate(&format!("{key}.provenance"))?;
        if self.provenance.rank == MaterialRank::Estimate && self.is_lower_bound {
            return Err(MaterialError::Invalid(format!(
                "property {key} has rank estimate and cannot be marked as a lower bound"
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CurvePoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PropertyCurve {
    pub name: String,
    pub x_quantity: String,
    pub x_unit: String,
    pub y_quantity: String,
    pub y_unit: String,
    pub points: Vec<CurvePoint>,
    pub valid_x_range: ValidRange,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_error: Option<String>,
    pub provenance: ValueProvenance,
}

impl PropertyCurve {
    fn validate(&self) -> Result<(), MaterialError> {
        if self.name.trim().is_empty() {
            return Err(MaterialError::Invalid(
                "curve name must not be empty".into(),
            ));
        }
        if self.points.len() < 2 {
            return Err(MaterialError::Invalid(format!(
                "curve {} must have at least two points",
                self.name
            )));
        }
        for pair in self.points.windows(2) {
            if !pair[0].x.is_finite()
                || !pair[0].y.is_finite()
                || !pair[1].x.is_finite()
                || !pair[1].y.is_finite()
            {
                return Err(MaterialError::Invalid(format!(
                    "curve {} contains non-finite coordinates",
                    self.name
                )));
            }
            if pair[1].x <= pair[0].x {
                return Err(MaterialError::Invalid(format!(
                    "curve {} x values must strictly increase",
                    self.name
                )));
            }
        }
        self.valid_x_range
            .validate(&format!("curve {}.valid_x_range", self.name))?;
        self.provenance
            .validate(&format!("curve {}.provenance", self.name))?;
        Ok(())
    }

    pub fn evaluate(&self, x: f64) -> (f64, bool) {
        let in_range = self.valid_x_range.contains(x);
        if x <= self.points[0].x {
            return (self.points[0].y, in_range);
        }
        let last = self.points[self.points.len() - 1];
        if x >= last.x {
            return (last.y, in_range);
        }
        for pair in self.points.windows(2) {
            if x >= pair[0].x && x <= pair[1].x {
                let t = (x - pair[0].x) / (pair[1].x - pair[0].x);
                let y = pair[0].y + t * (pair[1].y - pair[0].y);
                return (y, in_range);
            }
        }
        (last.y, in_range)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MaterialRecord {
    pub id: String,
    pub name: String,
    pub kind: MaterialKind,
    pub default_condition: String,
    pub source_summary: String,
    pub license: String,
    pub rank: MaterialRank,
    pub properties: BTreeMap<String, MaterialValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<PropertyCurve>,
}

impl MaterialRecord {
    pub fn validate(&self) -> Result<(), MaterialError> {
        if self.id.trim().is_empty()
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(MaterialError::Invalid(
                "material id must be non-empty ASCII letters, digits, '-' or '_'".into(),
            ));
        }
        if self.name.trim().is_empty() {
            return Err(MaterialError::Invalid(
                "material name must not be empty".into(),
            ));
        }
        if self.source_summary.trim().is_empty() || self.license.trim().is_empty() {
            return Err(MaterialError::Invalid(
                "material record must state source_summary and license".into(),
            ));
        }
        if self.properties.is_empty() {
            return Err(MaterialError::Invalid(
                "material record must contain at least one property".into(),
            ));
        }
        for (key, value) in &self.properties {
            value.validate(key)?;
        }
        for curve in &self.curves {
            curve.validate()?;
        }
        Ok(())
    }

    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, MaterialError> {
        let record: Self = serde_json::from_slice(bytes)?;
        record.validate()?;
        Ok(record)
    }

    pub fn from_file(path: &Path) -> Result<Self, MaterialError> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_MATERIAL_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MATERIAL_FILE_BYTES {
            return Err(MaterialError::TooLarge {
                limit: MAX_MATERIAL_FILE_BYTES,
            });
        }
        Self::from_json_bytes(&bytes)
    }

    pub fn digest(&self) -> Result<String, MaterialError> {
        let bytes = serde_json::to_vec(self)?;
        Ok(sha256_bytes(&bytes))
    }

    pub fn temperature_range_k(&self) -> Option<[f64; 2]> {
        let mut min = f64::NEG_INFINITY;
        let mut max = f64::INFINITY;
        let mut found = false;
        for value in self.properties.values() {
            let r = &value.provenance.temperature_range_k;
            min = min.max(r.min);
            max = max.min(r.max);
            found = true;
        }
        (found && min <= max).then_some([min, max])
    }

    pub fn thickness_range_m(&self) -> Option<[f64; 2]> {
        let mut min = f64::NEG_INFINITY;
        let mut max = f64::INFINITY;
        let mut found = false;
        for value in self.properties.values() {
            if let Some(r) = &value.provenance.thickness_range_m {
                min = min.max(r.min);
                max = max.min(r.max);
                found = true;
            }
        }
        (found && min <= max).then_some([min, max])
    }

    pub fn plastic_strain_range(&self) -> Option<[f64; 2]> {
        self.curves
            .iter()
            .find(|c| c.name == "plasticity_true_stress_strain")
            .map(|c| c.valid_x_range.as_array())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MaterialOperatingConditions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operating_temperature_k: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness_m: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MaterialValidRanges {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature_k: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness_m: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plastic_strain: Option<[f64; 2]>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MaterialOrigin {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operating_temperature_k: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid: Option<MaterialValidRanges>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength_pa: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength_is_lower_bound: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResolvedMaterial {
    pub kind: MaterialKind,
    pub scalars: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plasticity_curve: Option<Vec<CurvePoint>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub temperature_curves: BTreeMap<String, Vec<CurvePoint>>,
    pub origin: MaterialOrigin,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl ResolvedMaterial {
    pub fn to_general_material(
        &self,
        name: crate::RegionName,
        stress_free_temperature_k: Option<f64>,
    ) -> crate::general::Material {
        use crate::general;
        let elastic = match (
            self.scalars.get("young_modulus_pa").copied(),
            self.scalars.get("poisson_ratio").copied(),
        ) {
            (Some(young_modulus_pa), Some(poisson_ratio)) => Some(general::Elastic {
                young_modulus_pa,
                poisson_ratio,
            }),
            _ => None,
        };
        let plastic = self.plasticity_curve.as_ref().map(|pts| general::Plastic {
            hardening: general::Hardening::Isotropic,
            curve: pts
                .iter()
                .map(|p| general::YieldPoint {
                    plastic_strain: p.x,
                    true_stress_pa: p.y,
                    temperature_k: None,
                })
                .collect(),
            cyclic_hardening: None,
        });
        let thermal =
            self.scalars
                .get("thermal_conductivity_w_mk")
                .copied()
                .map(|conductivity_w_m_k| general::Thermal {
                    conductivity_w_m_k,
                    specific_heat_j_kg_k: self.scalars.get("specific_heat_j_kgk").copied(),
                });
        let expansion = self
            .scalars
            .get("thermal_expansion_1_k")
            .copied()
            .filter(|_| self.kind == MaterialKind::Solid)
            .map(|coefficient_per_k| general::Expansion {
                coefficient_per_k,
                stress_free_temperature_k: stress_free_temperature_k.unwrap_or(293.15),
            });
        let fluid =
            self.scalars
                .get("kinematic_viscosity_m2_s")
                .copied()
                .map(|kinematic_viscosity_m2_s| {
                    let prandtl_number = match (
                        self.scalars.get("dynamic_viscosity_pa_s").copied(),
                        self.scalars.get("specific_heat_j_kgk").copied(),
                        self.scalars.get("thermal_conductivity_w_mk").copied(),
                    ) {
                        (Some(mu), Some(cp), Some(k)) if k > 0.0 => Some(mu * cp / k),
                        _ => None,
                    };
                    general::FluidLaw {
                        kinematic_viscosity_m2_s,
                        prandtl_number,
                        volume_expansion_per_k: self.scalars.get("thermal_expansion_1_k").copied(),
                    }
                });
        let origin = general::MaterialOrigin {
            record: self.origin.record.clone(),
            record_digest: self.origin.record_digest.clone(),
            operating_temperature_k: self.origin.operating_temperature_k,
            thickness_m: self.origin.thickness_m,
            valid: self.origin.valid.as_ref().map(|v| general::ValidRange {
                temperature_k: v.temperature_k,
                thickness_m: v.thickness_m,
                plastic_strain: v.plastic_strain,
            }),
            strength_pa: self.origin.strength_pa,
            strength_is_lower_bound: self.origin.strength_is_lower_bound,
        };
        let orthotropic = match (
            self.scalars.get("e1_pa").copied(),
            self.scalars.get("e2_pa").copied(),
            self.scalars.get("e3_pa").copied(),
            self.scalars.get("nu12").copied(),
            self.scalars.get("nu13").copied(),
            self.scalars.get("nu23").copied(),
            self.scalars.get("g12_pa").copied(),
            self.scalars.get("g13_pa").copied(),
            self.scalars.get("g23_pa").copied(),
        ) {
            (
                Some(e1_pa),
                Some(e2_pa),
                Some(e3_pa),
                Some(nu12),
                Some(nu13),
                Some(nu23),
                Some(g12_pa),
                Some(g13_pa),
                Some(g23_pa),
            ) => Some(general::OrthotropicElastic {
                e1_pa,
                e2_pa,
                e3_pa,
                nu12,
                nu13,
                nu23,
                g12_pa,
                g13_pa,
                g23_pa,
            }),
            _ => None,
        };
        let hyperelastic = match (
            self.scalars.get("c10_pa").copied(),
            self.scalars.get("d1_per_pa").copied(),
        ) {
            (Some(c10_pa), Some(d1_per_pa)) => {
                Some(general::HyperelasticLaw::NeoHooke { c10_pa, d1_per_pa })
            }
            _ => None,
        };
        let hyperfoam = match (
            self.scalars.get("hyperfoam_mu1_pa").copied(),
            self.scalars.get("hyperfoam_alpha1").copied(),
            self.scalars.get("hyperfoam_beta1").copied(),
        ) {
            (Some(mu_pa), Some(alpha), Some(beta)) => Some(general::HyperfoamLaw {
                terms: vec![general::HyperfoamTerm { mu_pa, alpha, beta }],
            }),
            _ => None,
        };
        let creep = match (
            self.scalars.get("creep_norton_a").copied(),
            self.scalars.get("creep_norton_n").copied(),
            self.scalars.get("creep_norton_m").copied(),
        ) {
            (Some(coefficient_a), Some(stress_exponent_n), Some(time_exponent_m)) => {
                Some(general::CreepLaw::Norton {
                    coefficient_a,
                    stress_exponent_n,
                    time_exponent_m,
                })
            }
            _ => None,
        };
        general::Material {
            name,
            density_kg_m3: self.scalars.get("density_kg_m3").copied(),
            elastic,
            plastic,
            thermal,
            expansion,
            fluid,
            fatigue: None,
            origin: Some(origin),
            elastic_temperature: None,
            orthotropic,
            anisotropic: None,
            creep,
            rate_dependent: None,
            hyperelastic,
            hyperfoam,
            viscoelastic: None,
            user_law: None,
        }
    }
}

pub fn resolve_material(
    record: &MaterialRecord,
    conditions: &MaterialOperatingConditions,
) -> Result<ResolvedMaterial, MaterialError> {
    record.validate()?;
    let mut scalars = BTreeMap::new();
    for (key, value) in &record.properties {
        scalars.insert(key.clone(), value.value);
    }

    let mut plasticity_curve = None;
    let mut temperature_curves = BTreeMap::new();
    let mut warnings = Vec::new();

    for curve in &record.curves {
        if curve.name == "plasticity_true_stress_strain" {
            plasticity_curve = Some(curve.points.clone());
        } else if curve.x_quantity == "temperature" {
            temperature_curves.insert(curve.name.clone(), curve.points.clone());
            if let Some(temp_k) = conditions.operating_temperature_k {
                let (val, in_range) = curve.evaluate(temp_k);
                if let Some(target_key) = target_property_for_curve(&curve.name) {
                    scalars.insert(target_key.to_owned(), val);
                }
                if !in_range {
                    warnings.push(format!(
                        "operating temperature {temp_k:.2} K is outside curve {} valid range [{:.2}, {:.2}] {}",
                        curve.name, curve.valid_x_range.min, curve.valid_x_range.max, curve.valid_x_range.unit
                    ));
                }
            }
        }
    }

    if conditions.operating_temperature_k.is_some()
        && temperature_curves.contains_key("density_vs_temperature")
        && temperature_curves.contains_key("kinematic_viscosity_vs_temperature")
        && scalars.contains_key("dynamic_viscosity_pa_s")
    {
        let dynamic = scalars["density_kg_m3"] * scalars["kinematic_viscosity_m2_s"];
        scalars.insert("dynamic_viscosity_pa_s".into(), dynamic);
    }

    let temp_range = record.temperature_range_k();
    let thickness_range = record.thickness_range_m();
    let plastic_range = record.plastic_strain_range();

    if let (Some(temp_k), Some([min_t, max_t])) = (conditions.operating_temperature_k, temp_range)
        && (temp_k < min_t || temp_k > max_t)
    {
        warnings.push(format!(
            "operating temperature {temp_k:.2} K is outside material valid range [{min_t:.2}, {max_t:.2}] K"
        ));
    }
    if let (Some(thick_m), Some([min_th, max_th])) = (conditions.thickness_m, thickness_range)
        && (thick_m < min_th || thick_m > max_th)
    {
        warnings.push(format!(
            "thickness {thick_m:.6} m is outside material valid range [{min_th:.6}, {max_th:.6}] m"
        ));
    }

    let yield_prop = record.properties.get("yield_strength_pa");
    let strength_pa = scalars
        .get("yield_strength_pa")
        .copied()
        .or_else(|| yield_prop.map(|v| v.value));
    let strength_is_lower_bound =
        yield_prop.map(|v| v.is_lower_bound && v.provenance.rank != MaterialRank::Estimate);
    if let Some(prop) = yield_prop {
        if prop.provenance.rank == MaterialRank::Estimate {
            warnings.push(
                "strength value has rank estimate and cannot support a strength claim; supply verified lower-bound data"
                    .into(),
            );
        } else if !prop.is_lower_bound {
            warnings.push(
                "strength value is not marked as a lower bound; claims require lower-bound strength"
                    .into(),
            );
        }
    }

    let valid = if temp_range.is_some() || thickness_range.is_some() || plastic_range.is_some() {
        Some(MaterialValidRanges {
            temperature_k: temp_range,
            thickness_m: thickness_range,
            plastic_strain: plastic_range,
        })
    } else {
        None
    };

    let origin = MaterialOrigin {
        record: Some(record.id.clone()),
        record_digest: Some(record.digest()?),
        operating_temperature_k: conditions.operating_temperature_k,
        thickness_m: conditions.thickness_m,
        valid,
        strength_pa,
        strength_is_lower_bound,
    };

    Ok(ResolvedMaterial {
        kind: record.kind,
        scalars,
        plasticity_curve,
        temperature_curves,
        origin,
        warnings,
    })
}

fn target_property_for_curve(curve_name: &str) -> Option<&'static str> {
    match curve_name {
        "young_modulus_vs_temperature" => Some("young_modulus_pa"),
        "yield_strength_vs_temperature" => Some("yield_strength_pa"),
        "density_vs_temperature" => Some("density_kg_m3"),
        "kinematic_viscosity_vs_temperature" => Some("kinematic_viscosity_m2_s"),
        "thermal_conductivity_vs_temperature" => Some("thermal_conductivity_w_mk"),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct CustomSolidInput {
    pub id: String,
    pub name: String,
    pub source: String,
    pub condition: String,
    pub scatter: String,
    pub rank: MaterialRank,
    pub young_modulus_pa: f64,
    pub poisson_ratio: f64,
    pub density_kg_m3: f64,
    pub yield_strength_pa: Option<f64>,
    pub strength_is_lower_bound: bool,
    pub thickness_range_m: Option<[f64; 2]>,
    pub temperature_range_k: [f64; 2],
}

pub fn build_custom_solid_record(input: CustomSolidInput) -> Result<MaterialRecord, MaterialError> {
    let temp_range = ValidRange::new(
        input.temperature_range_k[0],
        input.temperature_range_k[1],
        "K",
    );
    let thick_range = input
        .thickness_range_m
        .map(|[lo, hi]| ValidRange::new(lo, hi, "m"));
    let prov = ValueProvenance {
        source: input.source.clone(),
        license: "Customer supplied".into(),
        condition: input.condition.clone(),
        thickness_range_m: thick_range,
        temperature_range_k: temp_range.clone(),
        scatter: input.scatter,
        rank: input.rank,
    };
    let mut properties = BTreeMap::new();
    properties.insert(
        "young_modulus_pa".into(),
        MaterialValue {
            value: input.young_modulus_pa,
            unit: "Pa".into(),
            is_lower_bound: false,
            valid_range: temp_range.clone(),
            provenance: prov.clone(),
        },
    );
    properties.insert(
        "poisson_ratio".into(),
        MaterialValue {
            value: input.poisson_ratio,
            unit: "1".into(),
            is_lower_bound: false,
            valid_range: temp_range.clone(),
            provenance: prov.clone(),
        },
    );
    properties.insert(
        "density_kg_m3".into(),
        MaterialValue {
            value: input.density_kg_m3,
            unit: "kg/m^3".into(),
            is_lower_bound: false,
            valid_range: temp_range.clone(),
            provenance: prov.clone(),
        },
    );
    if let Some(yield_pa) = input.yield_strength_pa {
        properties.insert(
            "yield_strength_pa".into(),
            MaterialValue {
                value: yield_pa,
                unit: "Pa".into(),
                is_lower_bound: input.strength_is_lower_bound,
                valid_range: temp_range,
                provenance: prov,
            },
        );
    }
    let record = MaterialRecord {
        id: input.id,
        name: input.name,
        kind: MaterialKind::Solid,
        default_condition: input.condition,
        source_summary: input.source,
        license: "Customer supplied".into(),
        rank: input.rank,
        properties,
        curves: Vec::new(),
    };
    record.validate()?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_verify::Verdict;

    #[test]
    fn builtin_library_records_are_valid_and_honest() {
        let records = builtin_library();
        assert!(records.len() >= 8);
        for record in &records {
            record.validate().expect("builtin record must validate");
            assert!(
                !record.license.contains("WebBook"),
                "builtin record {} must not redistribute NIST WebBook SRD",
                record.id
            );
            for (key, value) in &record.properties {
                if value.provenance.rank == MaterialRank::Estimate {
                    assert!(
                        !value.is_lower_bound,
                        "estimate property {key} on {} must not claim lower_bound",
                        record.id
                    );
                }
            }
        }
    }

    #[test]
    fn builtin_estimate_strength_warns_in_material_valid_range() {
        let al = find_builtin("al-6061-t6").expect("al-6061-t6 exists");
        let resolved = resolve_material(
            &al,
            &MaterialOperatingConditions {
                operating_temperature_k: Some(293.0),
                thickness_m: None,
            },
        )
        .expect("resolve");
        assert!(
            resolved.warnings.iter().any(|w| w.contains("estimate")),
            "expected estimate strength warning, got {:?}",
            resolved.warnings
        );
        assert_eq!(resolved.origin.strength_is_lower_bound, Some(false));
        let check = check_material_validity(&MaterialCheckInput {
            origin: Some(resolved.origin),
            observed_temperature_k: Some([290.0, 293.0]),
            max_plastic_strain: None,
            max_von_mises_pa: Some(50e6),
        });
        assert_eq!(check.outcome.verdict, Verdict::Warn);
        assert!(check.outcome.reason.contains("lower bound"));
    }

    #[test]
    fn fluid_estimates_warn_away_from_room_temperature() {
        for (id, temperature) in [
            ("water-liquid", 278.15),
            ("water-liquid", 313.15),
            ("air-dry-std", 373.15),
        ] {
            let record = find_builtin(id).unwrap();
            let resolved = resolve_material(
                &record,
                &MaterialOperatingConditions {
                    operating_temperature_k: Some(temperature),
                    thickness_m: None,
                },
            )
            .unwrap();
            assert!(
                resolved
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("outside material valid range")),
                "{id} at {temperature} K: {:?}",
                resolved.warnings
            );
        }
    }

    #[test]
    fn air_viscosities_agree_at_and_between_temperature_samples() {
        let air = find_builtin("air-dry-std").unwrap();
        for temperature in [293.15, 313.15, 373.15] {
            let resolved = resolve_material(
                &air,
                &MaterialOperatingConditions {
                    operating_temperature_k: Some(temperature),
                    thickness_m: None,
                },
            )
            .unwrap();
            let values = &resolved.scalars;
            let dynamic = values["dynamic_viscosity_pa_s"];
            let product = values["density_kg_m3"] * values["kinematic_viscosity_m2_s"];
            assert!(
                (dynamic - product).abs() < product * 1e-12,
                "{temperature} K: {dynamic} vs {product}"
            );
            if temperature == 293.15 {
                assert!(resolved.warnings.is_empty());
            }
        }
    }

    #[test]
    fn resolve_evaluates_temperature_curve_and_warns_outside_range() {
        let al = find_builtin("al-6061-t6").expect("al-6061-t6 exists");
        let in_range = resolve_material(
            &al,
            &MaterialOperatingConditions {
                operating_temperature_k: Some(200.0),
                thickness_m: None,
            },
        )
        .expect("in-range resolve");
        let e_at_200 = in_range.scalars["young_modulus_pa"];
        let e_at_293 = al.properties["young_modulus_pa"].value;
        assert!(e_at_200 > e_at_293 && e_at_200 < 80e9);

        let out_of_range = resolve_material(
            &al,
            &MaterialOperatingConditions {
                operating_temperature_k: Some(550.0),
                thickness_m: None,
            },
        )
        .expect("out-of-range resolve");
        assert!(!out_of_range.warnings.is_empty());
        let check = check_material_validity(&MaterialCheckInput {
            origin: Some(out_of_range.origin),
            observed_temperature_k: Some([294.0, 550.0]),
            max_plastic_strain: Some(0.12),
            max_von_mises_pa: Some(260e6),
        });
        assert_eq!(check.outcome.verdict, Verdict::Warn);
        assert!(check.outcome.reason.contains("temperature"));
        assert!(check.outcome.reason.contains("plastic strain"));
    }

    #[test]
    fn missing_origin_returns_not_applicable() {
        let check = check_material_validity(&MaterialCheckInput {
            origin: None,
            observed_temperature_k: None,
            max_plastic_strain: None,
            max_von_mises_pa: None,
        });
        assert_eq!(check.outcome.verdict, Verdict::NotApplicable);
    }

    #[test]
    fn custom_record_round_trips_and_flags_non_lower_bound_strength() {
        let record = build_custom_solid_record(CustomSolidInput {
            id: "cust-alloy-1".into(),
            name: "Customer Alloy 1".into(),
            source: "In-house tensile coupons lot 42".into(),
            condition: "Extruded bar, T5".into(),
            scatter: "Mean of 3 coupons (not lower bound)".into(),
            rank: MaterialRank::CustomerMeasured,
            young_modulus_pa: 70e9,
            poisson_ratio: 0.33,
            density_kg_m3: 2710.0,
            yield_strength_pa: Some(260e6),
            strength_is_lower_bound: false,
            thickness_range_m: Some([0.002, 0.010]),
            temperature_range_k: [273.15, 373.15],
        })
        .expect("custom record");
        let resolved = resolve_material(
            &record,
            &MaterialOperatingConditions {
                operating_temperature_k: Some(300.0),
                thickness_m: Some(0.005),
            },
        )
        .expect("resolve");
        assert!(!resolved.warnings.is_empty());
        let check = check_material_validity(&MaterialCheckInput {
            origin: Some(resolved.origin),
            observed_temperature_k: Some([295.0, 305.0]),
            max_plastic_strain: None,
            max_von_mises_pa: Some(100e6),
        });
        assert_eq!(check.outcome.verdict, Verdict::Warn);
        assert!(check.outcome.reason.contains("lower bound"));
    }

    #[test]
    fn resolved_material_converts_to_general_case_and_parses_cleanly() {
        let al = find_builtin("al-6061-t6").expect("al-6061-t6");
        let resolved = resolve_material(
            &al,
            &MaterialOperatingConditions {
                operating_temperature_k: Some(550.0),
                thickness_m: Some(0.003),
            },
        )
        .expect("resolve");
        let general_mat = resolved
            .to_general_material(crate::RegionName::new("material", "al6061").unwrap(), None);
        let case_json = serde_json::json!({
            "version": 3,
            "intent": "Verify material origin integration with version 3 case.",
            "materials": [general_mat],
            "bodies": [{"name": "beam", "regions": ["beam"], "material": "al6061"}],
            "steps": [{
                "name": "load",
                "analysis": "static",
                "displacement": "small",
                "conditions": [
                    {"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]},
                    {"region": "tip", "condition": "surface_force", "force_n": [0.0, 0.0, -100.0]}
                ]
            }]
        });
        let parsed = crate::GeneralCase::parse(case_json.to_string().as_bytes())
            .expect("general case with resolved material must parse");
        let check =
            check_general_case_materials(&parsed, None, None, &[("beam".into(), 100e6)].into());
        assert_eq!(check.outcome.verdict, Verdict::Warn);
        assert!(check.outcome.reason.contains("temperature"));
    }

    fn two_bodies() -> crate::GeneralCase {
        let material = |name: &str, strength_pa: f64| {
            serde_json::json!({
                "name": name,
                "elastic": {"young_modulus_pa": 1e11, "poisson_ratio": 0.3},
                "origin": {"strength_pa": strength_pa, "strength_is_lower_bound": true}
            })
        };
        let case = serde_json::json!({
            "version": 3,
            "intent": "Load a strong and a weak part.",
            "materials": [material("strong", 9e8), material("weak", 1e8)],
            "bodies": [
                {"name": "bolt", "regions": ["bolt"], "material": "strong"},
                {"name": "plate", "regions": ["plate"], "material": "weak"}
            ],
            "interactions": [{"kind": "bonded", "bodies": ["bolt", "plate"]}],
            "steps": [{
                "name": "load",
                "analysis": "static",
                "displacement": "small",
                "conditions": [
                    {"region": "root", "condition": "fixed", "axes": ["x", "y", "z"]},
                    {"region": "tip", "condition": "surface_force", "force_n": [0.0, 0.0, -100.0]}
                ]
            }]
        });
        crate::GeneralCase::parse(case.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn the_stress_of_a_strong_body_is_not_compared_with_a_weak_one() {
        let check = |bolt_pa: f64, plate_pa: f64| {
            let peaks = BTreeMap::from([("bolt".into(), bolt_pa), ("plate".into(), plate_pa)]);
            check_general_case_materials(&two_bodies(), None, None, &peaks).outcome
        };
        assert_eq!(check(5e8, 5e7).verdict, Verdict::Pass);
        for (bolt_pa, plate_pa) in [(5e8, 2e8), (1e9, 5e7)] {
            assert_eq!(check(bolt_pa, plate_pa).verdict, Verdict::Warn);
        }
    }
}
