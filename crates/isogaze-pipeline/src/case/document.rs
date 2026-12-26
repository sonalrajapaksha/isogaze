use super::GeneralCase;
use super::{
    CaseError,
    reader::{Fields, Value},
};
use crate::{Case, SolveError, Solver, geometry::norm};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, fs::File, io::Read, path::Path};

pub(crate) const DOCUMENT_BYTES: u64 = 1 << 20;
const REGION_NAME_BYTES: usize = 64;
pub(crate) const MINIMUM_FORCE_N: f64 = 1e-9;
const LAMINAR_REYNOLDS_LIMIT: f64 = 2000.;
const LENGTH_M: (f64, f64) = (1e-6, 1e4);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct RegionName(String);

impl RegionName {
    pub fn new(field: &str, name: &str) -> Result<Self, CaseError> {
        if name.len() <= REGION_NAME_BYTES
            && name.starts_with(|first: char| first.is_ascii_alphabetic())
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        {
            Ok(Self(name.into()))
        } else {
            Err(CaseError::InvalidRegionName {
                field: field.into(),
                name: name.chars().take(REGION_NAME_BYTES).collect(),
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn folded(&self) -> String {
        self.0.to_ascii_lowercase()
    }
}

impl fmt::Display for RegionName {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RegionKind {
    Boundary,
    Volume,
}

impl fmt::Display for RegionKind {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Boundary => "boundary",
            Self::Volume => "volume",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MeshRegion {
    pub name: RegionName,
    pub kind: RegionKind,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum CaseDocument {
    Structured(Case),
    External(ExternalCase),
    General(GeneralCase),
}

impl CaseDocument {
    pub fn read(path: &Path) -> Result<Self, SolveError> {
        Self::parse(&read_document(path)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, SolveError> {
        match document_version(bytes)? {
            1 => Case::parse(bytes).map(Self::Structured),
            2 => Ok(ExternalCase::parse(bytes).map(Self::External)?),
            _ => Ok(GeneralCase::parse(bytes).map(Self::General)?),
        }
    }

    pub fn solver(&self) -> Solver {
        match self {
            Self::Structured(case) => case.solver(),
            Self::External(case) => case.solver(),
            Self::General(case) => case.solver(),
        }
    }

    pub fn reference_relative_tolerance(&self) -> Option<f64> {
        match self {
            Self::Structured(case) => Some(case.reference_relative_tolerance),
            Self::External(case) => match &case.problem {
                Problem::LaminarPipeFlow(flow) => flow.reference.map(|r| r.relative_tolerance),
                Problem::LinearStaticCantilever(solid) => {
                    solid.reference.map(|r| r.relative_tolerance)
                }
            },
            Self::General(case) => case
                .outputs
                .iter()
                .find(|output| {
                    matches!(
                        output.quantity,
                        crate::general::Quantity::PressureDrop { .. }
                    )
                })
                .and_then(|output| output.expected.as_ref())
                .map(|expected| expected.relative_tolerance),
        }
    }
}

impl CaseDocument {
    pub(crate) fn solver_settings(&self) -> Result<serde_json::Value, SolveError> {
        let mut settings = serde_json::to_value(self)
            .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
        match self {
            Self::Structured(_) => settings
                .as_object_mut()
                .map(|case| case.remove("reference_relative_tolerance")),
            Self::External(_) => settings
                .get_mut("reference")
                .and_then(serde_json::Value::as_object_mut)
                .map(|reference| reference.remove("relative_tolerance")),
            Self::General(_) => {
                for output in settings
                    .get_mut("outputs")
                    .and_then(serde_json::Value::as_array_mut)
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_object_mut)
                {
                    output.remove("expected");
                    output.remove("relative_accuracy");
                }
                settings.as_object_mut().map(|case| case.remove("intent"))
            }
        };
        Ok(settings)
    }
}

impl<'de> Deserialize<'de> for CaseDocument {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let document = serde_json::Value::deserialize(deserializer)?;
        Self::parse(document.to_string().as_bytes()).map_err(D::Error::custom)
    }
}

pub(crate) fn read_document(path: &Path) -> Result<Vec<u8>, SolveError> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(DOCUMENT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > DOCUMENT_BYTES {
        return Err(CaseError::TooLarge {
            limit: DOCUMENT_BYTES,
        }
        .into());
    }
    Ok(bytes)
}

pub(crate) fn document_version(bytes: &[u8]) -> Result<u32, CaseError> {
    let found = Value::parse(bytes)?
        .fields()?
        .required("version")?
        .number()?;
    if [1., 2., 3.].contains(&found) {
        Ok(found as u32)
    } else {
        Err(CaseError::UnsupportedVersion {
            found: found.to_string(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExternalCase {
    version: u32,
    #[serde(flatten)]
    problem: Problem,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum Problem {
    LaminarPipeFlow(FlowCase),
    LinearStaticCantilever(SolidCase),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlowCase {
    pub fluid: Fluid,
    pub boundaries: Vec<FlowBoundary>,
    pub solver: FlowSolver,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<FlowReference>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fluid {
    pub regions: Vec<RegionName>,
    pub density_kg_m3: f64,
    pub kinematic_viscosity_m2_s: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlowBoundary {
    pub region: RegionName,
    #[serde(flatten)]
    pub condition: FlowCondition,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "condition", rename_all = "snake_case")]
pub enum FlowCondition {
    VelocityInlet {
        mean_velocity_m_s: f64,
        profile: InletProfile,
    },
    PressureOutlet {
        gauge_pressure_pa: f64,
    },
    NoSlipWall,
    SlipWall,
    MovingWall {
        velocity_m_s: [f64; 3],
    },
    RotatingWall {
        origin_m: [f64; 3],
        axis: [f64; 3],
        rad_s: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InletProfile {
    Uniform,
    FullyDeveloped,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FlowSolver {
    pub iterations: u32,
    pub non_orthogonal_correctors: u32,
    pub pressure_relaxation: f64,
    pub velocity_relaxation: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "formula", rename = "hagen_poiseuille")]
pub struct FlowReference {
    pub radius_m: f64,
    pub length_m: f64,
    pub relative_tolerance: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SolidCase {
    pub materials: Vec<SolidMaterial>,
    pub boundaries: Vec<SolidBoundary>,
    pub solver: SolidSolver,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<SolidReference>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SolidMaterial {
    pub regions: Vec<RegionName>,
    pub young_modulus_pa: f64,
    pub poisson_ratio: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SolidBoundary {
    pub region: RegionName,
    #[serde(flatten)]
    pub condition: SolidCondition,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "condition", rename_all = "snake_case")]
pub enum SolidCondition {
    Fixed {
        #[serde(serialize_with = "axis_names")]
        axes: [bool; 3],
    },
    SurfaceForce {
        force_n: [f64; 3],
    },
    TractionFree,
}

pub(super) const AXES: [(&str, usize); 3] = [("x", 0), ("y", 1), ("z", 2)];

pub(super) fn axis_names<S: serde::Serializer>(
    axes: &[bool; 3],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(
        AXES.iter()
            .filter(|(_, axis)| axes[*axis])
            .map(|(name, _)| name),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SolidSolver {
    pub equation_solver: EquationSolver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EquationSolver {
    Direct,
    Iterative,
}

impl std::fmt::Display for EquationSolver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Direct => "direct",
            Self::Iterative => "iterative",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "formula", rename = "euler_bernoulli_tip_deflection")]
pub struct SolidReference {
    pub length_m: f64,
    pub width_m: f64,
    pub height_m: f64,
    pub relative_tolerance: f64,
}

impl ExternalCase {
    pub fn parse(bytes: &[u8]) -> Result<Self, CaseError> {
        let version = document_version(bytes)?;
        if version != 2 {
            return Err(CaseError::UnsupportedVersion {
                found: version.to_string(),
            });
        }
        let mut fields = Value::parse(bytes)?.fields()?;
        fields.required("version")?;
        let problem = match fields.required("problem")?.choice(&[
            ("laminar_pipe_flow", Solver::OpenFoam),
            ("linear_static_cantilever", Solver::Calculix),
        ])? {
            Solver::OpenFoam => Problem::LaminarPipeFlow(flow_case(&mut fields)?),
            Solver::Elmer | Solver::CodeAster => {
                return Err(CaseError::UnsupportedAnalysis(
                    "select the alternative solver by engine digest on a version 3 case".into(),
                ));
            }
            Solver::Calculix => Problem::LinearStaticCantilever(solid_case(&mut fields)?),
        };
        fields.finish()?;
        let case = Self { version, problem };
        case.require_distinct_regions()?;
        match &case.problem {
            Problem::LaminarPipeFlow(flow) => flow.validate()?,
            Problem::LinearStaticCantilever(solid) => solid.validate()?,
        }
        Ok(case)
    }

    pub fn problem(&self) -> &Problem {
        &self.problem
    }

    pub fn solver(&self) -> Solver {
        match self.problem {
            Problem::LaminarPipeFlow(_) => Solver::OpenFoam,
            Problem::LinearStaticCantilever(_) => Solver::Calculix,
        }
    }

    fn regions(&self) -> Vec<(&RegionName, RegionKind)> {
        let volumes: Vec<&RegionName> = match &self.problem {
            Problem::LaminarPipeFlow(flow) => flow.fluid.regions.iter().collect(),
            Problem::LinearStaticCantilever(solid) => solid
                .materials
                .iter()
                .flat_map(|material| &material.regions)
                .collect(),
        };
        let boundaries: Vec<&RegionName> = match &self.problem {
            Problem::LaminarPipeFlow(flow) => flow.boundaries.iter().map(|b| &b.region).collect(),
            Problem::LinearStaticCantilever(solid) => {
                solid.boundaries.iter().map(|b| &b.region).collect()
            }
        };
        volumes
            .into_iter()
            .map(|name| (name, RegionKind::Volume))
            .chain(
                boundaries
                    .into_iter()
                    .map(|name| (name, RegionKind::Boundary)),
            )
            .collect()
    }

    fn require_distinct_regions(&self) -> Result<(), CaseError> {
        distinct(self.regions().into_iter().map(|(name, _)| name)).map(|_| ())
    }

    pub fn check_regions(&self, available: &[MeshRegion]) -> Result<(), CaseError> {
        distinct(available.iter().map(|region| &region.name))?;
        let assigned = self.regions();
        for (name, expected) in &assigned {
            let found = available
                .iter()
                .find(|region| region.name == **name)
                .ok_or_else(|| CaseError::UnknownRegion {
                    region: name.to_string(),
                })?
                .kind;
            if found != *expected {
                return Err(CaseError::RegionKindMismatch {
                    region: name.to_string(),
                    expected: *expected,
                    found,
                });
            }
        }
        for region in available {
            if !assigned.iter().any(|(name, _)| **name == region.name) {
                let region_name = region.name.to_string();
                return Err(match region.kind {
                    RegionKind::Boundary => CaseError::MissingCondition {
                        region: region_name,
                    },
                    RegionKind::Volume => CaseError::MissingMaterial {
                        region: region_name,
                    },
                });
            }
        }
        Ok(())
    }
}

pub(super) fn distinct<'a>(names: impl Iterator<Item = &'a RegionName>) -> Result<(), CaseError> {
    let mut seen = BTreeMap::new();
    for name in names {
        if seen.insert(name.folded(), name).is_some() {
            return Err(CaseError::DuplicateRegion {
                region: name.to_string(),
            });
        }
    }
    Ok(())
}

impl FlowCase {
    pub(crate) fn inlet_velocity(&self) -> f64 {
        self.boundaries
            .iter()
            .find_map(|boundary| match boundary.condition {
                FlowCondition::VelocityInlet {
                    mean_velocity_m_s, ..
                } => Some(mean_velocity_m_s),
                _ => None,
            })
            .expect("a validated flow case has one inlet")
    }

    fn validate(&self) -> Result<(), CaseError> {
        let count = |matches: fn(&FlowCondition) -> bool| {
            self.boundaries
                .iter()
                .filter(|boundary| matches(&boundary.condition))
                .count()
        };
        require_one(
            "velocity_inlet",
            count(|condition| matches!(condition, FlowCondition::VelocityInlet { .. })),
        )?;
        require_one(
            "pressure_outlet",
            count(|condition| matches!(condition, FlowCondition::PressureOutlet { .. })),
        )?;
        if let Some(reference) = self.reference {
            self.require_laminar("reference.radius_m", reference.radius_m)?;
            let is_developed = |boundary: &FlowBoundary| {
                matches!(
                    boundary.condition,
                    FlowCondition::VelocityInlet {
                        profile: InletProfile::FullyDeveloped,
                        ..
                    }
                )
            };
            if !self.boundaries.iter().any(is_developed) {
                return Err(CaseError::InconsistentReference {
                    field: "reference.formula",
                    detail: "hagen_poiseuille holds for developed flow, and behind a uniform inlet the flow still develops. Set the inlet profile to fully_developed or remove the reference".into(),
                });
            }
        }
        Ok(())
    }

    pub(crate) fn require_laminar(&self, field: &str, radius_m: f64) -> Result<(), CaseError> {
        let reynolds = 2. * radius_m * self.inlet_velocity() / self.fluid.kinematic_viscosity_m2_s;
        if reynolds < LAMINAR_REYNOLDS_LIMIT {
            Ok(())
        } else {
            Err(CaseError::OutOfRange {
                field: format!("Reynolds number from {field}"),
                value: reynolds,
                range: format!("below {LAMINAR_REYNOLDS_LIMIT}"),
            })
        }
    }
}

impl SolidCase {
    fn validate(&self) -> Result<(), CaseError> {
        require_one(
            "surface_force",
            self.boundaries
                .iter()
                .filter(|b| matches!(b.condition, SolidCondition::SurfaceForce { .. }))
                .count(),
        )?;
        let held =
            self.boundaries
                .iter()
                .fold([false; 3], |held, boundary| match boundary.condition {
                    SolidCondition::Fixed { axes } => std::array::from_fn(|i| held[i] || axes[i]),
                    _ => held,
                });
        if let Some((axis, _)) = AXES.iter().find(|(_, axis)| !held[*axis]) {
            return Err(CaseError::UnderConstrained {
                detail: format!("no fixed boundary region holds the {axis} axis"),
            });
        }
        if self.reference.is_some() {
            let fixed: Vec<_> = self
                .boundaries
                .iter()
                .filter_map(|b| match b.condition {
                    SolidCondition::Fixed { axes } => Some(axes),
                    _ => None,
                })
                .collect();
            if self.materials.len() != 1 || fixed != [[true; 3]] {
                return Err(CaseError::InconsistentReference {
                    field: "reference",
                    detail: "a cantilever needs one material and one region fixed on x, y and z"
                        .into(),
                });
            }
        }
        Ok(())
    }
}

fn require_one(condition: &'static str, found: usize) -> Result<(), CaseError> {
    if found == 1 {
        Ok(())
    } else {
        Err(CaseError::ConditionCount {
            field: "boundaries",
            condition,
            found,
        })
    }
}

pub(super) fn region(value: Value) -> Result<RegionName, CaseError> {
    let path = value.path().to_owned();
    RegionName::new(&path, &value.text()?)
}

pub(super) fn nonempty(value: Value) -> Result<Vec<Value>, CaseError> {
    let field = value.path().to_owned();
    let items = value.list()?;
    if items.is_empty() {
        return Err(CaseError::WrongType {
            field,
            expected: "a nonempty list",
        });
    }
    Ok(items)
}

fn region_list(fields: &mut Fields) -> Result<Vec<RegionName>, CaseError> {
    nonempty(fields.required("regions")?)?
        .into_iter()
        .map(region)
        .collect()
}

fn flow_case(document: &mut Fields) -> Result<FlowCase, CaseError> {
    let mut fluid = document.required("fluid")?.fields()?;
    let parsed_fluid = Fluid {
        regions: region_list(&mut fluid)?,
        density_kg_m3: fluid.required("density_kg_m3")?.within(1e-3, 3e4)?,
        kinematic_viscosity_m2_s: fluid
            .required("kinematic_viscosity_m2_s")?
            .within(1e-9, 1e2)?,
    };
    fluid.finish()?;

    let boundaries = nonempty(document.required("boundaries")?)?
        .into_iter()
        .map(flow_boundary)
        .collect::<Result<_, _>>()?;

    let mut solver = document.required("solver")?.fields()?;
    let parsed_solver = FlowSolver {
        iterations: solver.required("iterations")?.integer(1, 100_000)?,
        non_orthogonal_correctors: solver
            .required("non_orthogonal_correctors")?
            .integer(0, 5)?,
        pressure_relaxation: solver.required("pressure_relaxation")?.within(0.05, 1.)?,
        velocity_relaxation: solver.required("velocity_relaxation")?.within(0.05, 1.)?,
    };
    solver.finish()?;

    let reference = document
        .optional("reference")
        .map(|value| {
            let mut fields = value.fields()?;
            fields
                .required("formula")?
                .choice(&[("hagen_poiseuille", ())])?;
            let reference = FlowReference {
                radius_m: length(&mut fields, "radius_m")?,
                length_m: length(&mut fields, "length_m")?,
                relative_tolerance: fields.required("relative_tolerance")?.between(0., 1.)?,
            };
            fields.finish()?;
            Ok(reference)
        })
        .transpose()?;
    Ok(FlowCase {
        fluid: parsed_fluid,
        boundaries,
        solver: parsed_solver,
        reference,
    })
}

fn length(fields: &mut Fields, name: &'static str) -> Result<f64, CaseError> {
    fields.required(name)?.within(LENGTH_M.0, LENGTH_M.1)
}

fn flow_boundary(value: Value) -> Result<FlowBoundary, CaseError> {
    #[derive(Clone, Copy)]
    enum Kind {
        Inlet,
        Outlet,
        Wall,
    }
    let mut fields = value.fields()?;
    let region = region(fields.required("region")?)?;
    let condition = match fields.required("condition")?.choice(&[
        ("velocity_inlet", Kind::Inlet),
        ("pressure_outlet", Kind::Outlet),
        ("no_slip_wall", Kind::Wall),
    ])? {
        Kind::Inlet => FlowCondition::VelocityInlet {
            mean_velocity_m_s: fields.required("mean_velocity_m_s")?.within(1e-9, 100.)?,
            profile: fields.required("profile")?.choice(&[
                ("uniform", InletProfile::Uniform),
                ("fully_developed", InletProfile::FullyDeveloped),
            ])?,
        },
        Kind::Outlet => FlowCondition::PressureOutlet {
            gauge_pressure_pa: fields.required("gauge_pressure_pa")?.within(-1e8, 1e8)?,
        },
        Kind::Wall => FlowCondition::NoSlipWall,
    };
    fields.finish()?;
    Ok(FlowBoundary { region, condition })
}

fn solid_case(document: &mut Fields) -> Result<SolidCase, CaseError> {
    let materials = nonempty(document.required("materials")?)?
        .into_iter()
        .map(|value| {
            let mut fields = value.fields()?;
            let material = SolidMaterial {
                regions: region_list(&mut fields)?,
                young_modulus_pa: fields.required("young_modulus_pa")?.within(1e3, 2e12)?,
                poisson_ratio: fields.required("poisson_ratio")?.between(-1., 0.5)?,
            };
            fields.finish()?;
            Ok(material)
        })
        .collect::<Result<_, CaseError>>()?;

    let boundaries = nonempty(document.required("boundaries")?)?
        .into_iter()
        .map(solid_boundary)
        .collect::<Result<_, _>>()?;

    let mut solver = document.required("solver")?.fields()?;
    let parsed_solver = SolidSolver {
        equation_solver: solver
            .required("equation_solver")?
            .choice(&[("direct", EquationSolver::Direct)])?,
    };
    solver.finish()?;

    let reference = document
        .optional("reference")
        .map(|value| {
            let mut fields = value.fields()?;
            fields
                .required("formula")?
                .choice(&[("euler_bernoulli_tip_deflection", ())])?;
            let reference = SolidReference {
                length_m: length(&mut fields, "length_m")?,
                width_m: length(&mut fields, "width_m")?,
                height_m: length(&mut fields, "height_m")?,
                relative_tolerance: fields.required("relative_tolerance")?.between(0., 1.)?,
            };
            fields.finish()?;
            Ok(reference)
        })
        .transpose()?;
    Ok(SolidCase {
        materials,
        boundaries,
        solver: parsed_solver,
        reference,
    })
}

fn solid_boundary(value: Value) -> Result<SolidBoundary, CaseError> {
    #[derive(Clone, Copy)]
    enum Kind {
        Fixed,
        Force,
        Free,
    }
    let mut fields = value.fields()?;
    let region = region(fields.required("region")?)?;
    let condition = match fields.required("condition")?.choice(&[
        ("fixed", Kind::Fixed),
        ("surface_force", Kind::Force),
        ("traction_free", Kind::Free),
    ])? {
        Kind::Fixed => {
            let axes = super::general::axes(fields.required("axes")?)?;
            SolidCondition::Fixed { axes }
        }
        Kind::Force => {
            let value = fields.required("force_n")?;
            let field = value.path().to_owned();
            let components = value
                .list()?
                .into_iter()
                .map(|component| component.within(-1e9, 1e9))
                .collect::<Result<Vec<_>, _>>()?;
            let force_n = <[f64; 3]>::try_from(components)
                .ok()
                .filter(|force| force.iter().any(|component| *component != 0.))
                .ok_or_else(|| CaseError::WrongType {
                    field: field.clone(),
                    expected: "three components in newtons with at least one nonzero",
                })?;
            let resultant = norm(force_n);
            if resultant < MINIMUM_FORCE_N {
                return Err(CaseError::OutOfRange {
                    field,
                    value: resultant,
                    range: format!("at least {MINIMUM_FORCE_N:e} N in total"),
                });
            }
            SolidCondition::SurfaceForce { force_n }
        }
        Kind::Free => SolidCondition::TractionFree,
    };
    fields.finish()?;
    Ok(SolidBoundary { region, condition })
}
