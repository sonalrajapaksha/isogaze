mod convert;
mod interactions;
mod materials;
mod parse;
mod rules;
mod section;

use super::RegionName;
use crate::EquationSolver;
use isogaze_verify::{Capability, Measure};
use serde::Serialize;

pub use convert::ConvertedCase;
pub use interactions::{Bolt, BoltModel, Contact, ContactBehaviour, Joint, JointMotion, Sliding};
pub use materials::*;
pub(in crate::case) use parse::axes;
pub use section::Section;

pub(crate) const VERSION: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GeneralCase {
    version: u32,
    pub(super) intent: String,
    pub(super) materials: Vec<Material>,
    pub(super) bodies: Vec<Body>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) interactions: Vec<Interaction>,
    pub(super) steps: Vec<Step>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) outputs: Vec<Output>,
    #[serde(skip_serializing_if = "EngineSettings::is_empty")]
    pub(super) engine: EngineSettings,
    #[serde(skip)]
    pub(super) capability: Capability,
}

impl GeneralCase {
    pub fn capability(&self) -> Capability {
        self.capability
    }

    pub fn intent(&self) -> &str {
        &self.intent
    }

    pub fn materials(&self) -> &[Material] {
        &self.materials
    }

    pub fn bodies(&self) -> &[Body] {
        &self.bodies
    }

    pub fn interactions(&self) -> &[Interaction] {
        &self.interactions
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }

    pub fn engine(&self) -> &EngineSettings {
        &self.engine
    }

    pub(crate) fn with_iterative_solver(mut self) -> Option<Self> {
        self.engine.calculix = Some(CalculixSettings {
            equation_solver: EquationSolver::Iterative,
        });
        self.check_engine().ok().map(|()| self)
    }

    pub fn material_of(&self, body: &Body) -> &Material {
        self.materials
            .iter()
            .find(|material| material.name == body.material)
            .expect("a parsed case defines the material of each body")
    }

    pub fn step(&self, name: &RegionName) -> Option<&Step> {
        self.steps.iter().find(|step| step.name == *name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Material {
    pub name: RegionName,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density_kg_m3: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elastic: Option<Elastic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plastic: Option<Plastic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thermal: Option<Thermal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expansion: Option<Expansion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fluid: Option<FluidLaw>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fatigue: Option<FatigueLaw>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<MaterialOrigin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elastic_temperature: Option<Vec<ElasticTemperaturePoint>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orthotropic: Option<OrthotropicElastic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anisotropic: Option<AnisotropicElastic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creep: Option<CreepLaw>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_dependent: Option<RateDependentLaw>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hyperelastic: Option<HyperelasticLaw>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hyperfoam: Option<HyperfoamLaw>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viscoelastic: Option<ViscoelasticLaw>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_law: Option<UserMaterialLaw>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FatigueLaw {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ultimate_strength_pa: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yield_strength_pa: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sn_coefficient_pa: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sn_exponent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endurance_limit_pa: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endurance_cycles: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ductility_coefficient: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ductility_exponent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cyclic_strength_coefficient_pa: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cyclic_hardening_exponent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scatter_log10_std: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MaterialOrigin {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_digest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operating_temperature_k: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thickness_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid: Option<ValidRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength_pa: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength_is_lower_bound: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ValidRange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature_k: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thickness_m: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plastic_strain: Option<[f64; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Elastic {
    pub young_modulus_pa: f64,
    pub poisson_ratio: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plastic {
    pub hardening: Hardening,
    pub curve: Vec<YieldPoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cyclic_hardening: Option<Vec<YieldPoint>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hardening {
    Isotropic,
    Kinematic,
    Combined,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct YieldPoint {
    pub plastic_strain: f64,
    pub true_stress_pa: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature_k: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Thermal {
    pub conductivity_w_m_k: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub specific_heat_j_kg_k: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Expansion {
    pub coefficient_per_k: f64,
    pub stress_free_temperature_k: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FluidLaw {
    pub kinematic_viscosity_m2_s: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prandtl_number: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_expansion_per_k: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Body {
    pub name: RegionName,
    pub regions: Vec<RegionName>,
    pub material: RegionName,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solid_order: Option<u8>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plies: Vec<crate::Ply>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_temperature_k: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation: Option<MaterialOrientation>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Interaction {
    Bonded { bodies: Vec<RegionName> },
    Contact(Contact),
    Bolt(Bolt),
    Joint(Joint),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub name: RegionName,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<RegionName>,
    #[serde(flatten)]
    pub analysis: Analysis,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "analysis", rename_all = "snake_case")]
pub enum Analysis {
    Static {
        displacement: DisplacementTheory,
        #[serde(skip_serializing_if = "Option::is_none")]
        increments: Option<Increments>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dynamic_start_s: Option<f64>,
    },
    Visco {
        displacement: DisplacementTheory,
        duration_s: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        increments: Option<Increments>,
    },
    Frequency {
        modes: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        covers_up_to_hz: Option<f64>,
        #[serde(skip_serializing_if = "is_zero")]
        rigid_body_modes: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        operating_speed_rad_s: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cyclic_symmetry: Option<CyclicSymmetry>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mass_scaling_time_s: Option<f64>,
    },
    Buckling {
        modes: u32,
    },
    Harmonic {
        from_hz: f64,
        to_hz: f64,
        points: u32,
        damping_ratio: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        damping_source: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        base_acceleration: Option<BaseAcceleration>,
    },
    Transient {
        method: TransientMethod,
        duration_s: f64,
        time_step_s: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        damping_ratio: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rayleigh_alpha_per_s: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rayleigh_beta_s: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        damping_source: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        base_acceleration: Option<BaseAcceleration>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        base_history: Vec<HistoryPoint>,
    },
    RandomVibration {
        from_hz: f64,
        to_hz: f64,
        damping_ratio: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        damping_source: Option<String>,
        direction: [f64; 3],
        psd_points: Vec<PsdPoint>,
    },
    ResponseSpectrum {
        combination: SpectrumCombination,
        damping_ratio: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        damping_source: Option<String>,
        direction: [f64; 3],
        spectrum_points: Vec<SpectrumPoint>,
    },
    Fatigue {
        method: FatigueMethod,
        #[serde(skip_serializing_if = "Option::is_none")]
        mean_stress: Option<MeanStressCorrection>,
        #[serde(skip_serializing_if = "Option::is_none")]
        load_ratio: Option<f64>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        load_history: Vec<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        surface_factor: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        surface_source: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        size_factor: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        size_source: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        stress_concentration_kt: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        weld_class_fat_mpa: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        weld_slope: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        weld_source: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        survival_probability: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        exposure_time_s: Option<f64>,
    },
    SteadyHeat,
    TransientHeat {
        duration_s: f64,
        time_step_s: f64,
    },
    SteadyFlow,
    NaturalConvection {
        gravity_m_s2: [f64; 3],
        reference_temperature_k: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BaseAcceleration {
    pub vector_m_s2: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CyclicSymmetry {
    pub sectors: u32,
    pub axis: [f64; 3],
    pub origin_m: [f64; 3],
    pub nodal_diameter: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransientMethod {
    Modal,
    Direct,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PsdPoint {
    pub frequency_hz: f64,
    pub value_m2_s4_hz: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpectrumCombination {
    Srss,
    Cqc,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SpectrumPoint {
    pub frequency_hz: f64,
    pub acceleration_m_s2: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FatigueMethod {
    StressLife,
    StrainLife,
    MultiaxialCriticalPlane,
    WeldHotSpot,
    VibrationDirlik,
    VibrationNarrowBand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MeanStressCorrection {
    None,
    Goodman,
    Gerber,
    Swt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplacementTheory {
    Small,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Increments {
    pub first: f64,
    pub smallest: f64,
    pub largest: f64,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Condition {
    #[serde(flatten)]
    pub target: Target,
    #[serde(flatten)]
    pub kind: ConditionKind,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<HistoryPoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Region(RegionName),
    Body(RegionName),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct HistoryPoint {
    pub time_s: f64,
    pub factor: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "condition", rename_all = "snake_case")]
pub enum ConditionKind {
    Fixed {
        #[serde(serialize_with = "super::document::axis_names")]
        axes: [bool; 3],
    },
    UniformDisplacement {
        #[serde(serialize_with = "super::document::axis_names")]
        axes: [bool; 3],
    },
    Displacement {
        displacement_m: [Option<f64>; 3],
    },
    SurfaceForce {
        force_n: [f64; 3],
    },
    Moment {
        vector_n_m: [f64; 3],
    },
    Pressure {
        pressure_pa: f64,
    },
    Centrifugal {
        origin_m: [f64; 3],
        axis: [f64; 3],
        rad_s: f64,
    },
    Free,
    UniformTemperature {
        temperature_k: f64,
    },
    Temperature {
        temperature_k: f64,
    },
    HeatFlux {
        heat_flux_w_m2: f64,
    },
    Convection {
        film_coefficient_w_m2_k: f64,
        ambient_temperature_k: f64,
    },
    HeatSource {
        heat_source_w_m3: f64,
    },
    Adiabatic,
    VelocityInlet {
        mean_velocity_m_s: f64,
        profile: super::InletProfile,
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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Output {
    pub name: RegionName,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<RegionName>,
    #[serde(flatten)]
    pub quantity: Quantity,
    pub relative_accuracy: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<Expected>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Expected {
    pub value: f64,
    pub relative_tolerance: f64,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "quantity", rename_all = "snake_case")]
pub enum Quantity {
    ContinuumIndex {
        place: Place,
        law: ContinuumLaw,
    },
    JointUtilization {
        face: RegionName,
        law: JointCriterion,
    },
    VoidGrowth {
        #[serde(flatten)]
        place: Place,
        critical_radius_ratio: f64,
    },
    CylinderStrength {
        bore: RegionName,
        outside: RegionName,
        shakedown: bool,
    },
    ModeI {
        upper_face: RegionName,
        lower_face: RegionName,
        tip_m: [f64; 3],
        distance_m: f64,
        plane_strain: bool,
        release_rate: bool,
    },
    NaturalFrequency {
        mode: u32,
    },
    BucklingFactor {
        mode: u32,
    },
    Displacement {
        #[serde(flatten)]
        place: Place,
        component: VectorComponent,
    },
    Stress {
        #[serde(flatten)]
        place: Place,
        component: StressComponent,
    },
    PlasticStrain {
        #[serde(flatten)]
        place: Place,
    },
    Strain {
        #[serde(flatten)]
        place: Place,
        component: StressComponent,
    },
    CreepStrain {
        #[serde(flatten)]
        place: Place,
    },
    ReactionForce {
        region: RegionName,
        component: VectorComponent,
    },
    ContactForce {
        contact: RegionName,
        component: VectorComponent,
    },
    ContactPressure {
        #[serde(flatten)]
        place: Place,
    },
    BoltForce {
        bolt: RegionName,
    },
    ResponseAmplitude {
        #[serde(flatten)]
        place: Place,
        component: VectorComponent,
        #[serde(skip_serializing_if = "Option::is_none")]
        frequency_hz: Option<f64>,
    },
    ResonanceFrequency {
        #[serde(flatten)]
        place: Place,
        component: VectorComponent,
    },
    TransientDisplacement {
        #[serde(flatten)]
        place: Place,
        component: VectorComponent,
        #[serde(skip_serializing_if = "Option::is_none")]
        time_s: Option<f64>,
    },
    TransientStress {
        #[serde(flatten)]
        place: Place,
        component: StressComponent,
        #[serde(skip_serializing_if = "Option::is_none")]
        time_s: Option<f64>,
    },
    RmsDisplacement {
        #[serde(flatten)]
        place: Place,
        component: VectorComponent,
        #[serde(skip_serializing_if = "Option::is_none")]
        sigma: Option<u32>,
    },
    RmsStress {
        #[serde(flatten)]
        place: Place,
        component: StressComponent,
        #[serde(skip_serializing_if = "Option::is_none")]
        sigma: Option<u32>,
    },
    SpectrumDisplacement {
        #[serde(flatten)]
        place: Place,
        component: VectorComponent,
    },
    SpectrumStress {
        #[serde(flatten)]
        place: Place,
        component: StressComponent,
    },
    CriticalSpeed {
        mode: u32,
    },
    FatigueLifeCycles {
        #[serde(flatten, skip_serializing_if = "Option::is_none")]
        place: Option<Place>,
    },
    FatigueDamage {
        #[serde(flatten, skip_serializing_if = "Option::is_none")]
        place: Option<Place>,
    },
    FatigueSafetyFactor {
        #[serde(flatten, skip_serializing_if = "Option::is_none")]
        place: Option<Place>,
    },
    Temperature {
        #[serde(flatten)]
        place: Place,
        #[serde(skip_serializing_if = "Option::is_none")]
        time_s: Option<f64>,
    },
    HeatFlow {
        region: RegionName,
        #[serde(skip_serializing_if = "Option::is_none")]
        direction: Option<HeatFlowDirection>,
        #[serde(skip_serializing_if = "Option::is_none")]
        symmetry_copies: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        per_area: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        time_s: Option<f64>,
    },
    VolumeFlow {
        region: RegionName,
    },
    PressureDrop {
        from: RegionName,
        to: RegionName,
    },
    NusseltNumber {
        region: RegionName,
        length_m: f64,
        temperature_difference_k: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HeatFlowDirection {
    Inward,
    Outward,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "joint", rename_all = "snake_case")]
pub enum JointCriterion {
    Weld {
        allowable_pa: f64,
    },
    Adhesive {
        peel_strength_pa: f64,
        shear_strength_pa: f64,
    },
    Gasket {
        minimum_pa: f64,
        maximum_pa: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "criterion", rename_all = "snake_case")]
pub enum ContinuumLaw {
    Concrete {
        tension_pa: f64,
        compression_pa: f64,
    },
    Soil {
        cohesion_pa: f64,
        friction_deg: f64,
    },
    Porous {
        cohesion_pa: f64,
        friction_deg: f64,
        biot: f64,
        pore_pressure_pa: f64,
    },
}

impl Quantity {
    pub fn measure(&self) -> Measure {
        let (kind, place) = match self {
            Self::ContinuumIndex { .. } => ("continuum_index", None),
            Self::JointUtilization { .. } => ("joint_utilization", None),
            Self::VoidGrowth { place, .. } => ("void_growth", Some(place)),
            Self::CylinderStrength {
                shakedown: true, ..
            } => ("shakedown_pressure", None),
            Self::CylinderStrength {
                shakedown: false, ..
            } => ("limit_pressure", None),
            Self::ModeI {
                release_rate: true, ..
            } => ("energy_release_rate", None),
            Self::ModeI {
                release_rate: false,
                ..
            } => ("stress_intensity", None),
            Self::NaturalFrequency { .. } => ("natural_frequency", None),
            Self::BucklingFactor { .. } => ("buckling_factor", None),
            Self::Displacement { place, .. } => ("displacement", Some(place)),
            Self::Stress { place, .. } => ("stress", Some(place)),
            Self::PlasticStrain { place } => ("plastic_strain", Some(place)),
            Self::Strain { place, .. } => ("strain", Some(place)),
            Self::CreepStrain { place } => ("creep_strain", Some(place)),
            Self::ReactionForce { .. } => ("reaction_force", None),
            Self::ContactForce { .. } => ("contact_force", None),
            Self::ContactPressure { place } => ("contact_pressure", Some(place)),
            Self::BoltForce { .. } => ("bolt_force", None),
            Self::ResponseAmplitude { place, .. } => ("response_amplitude", Some(place)),
            Self::ResonanceFrequency { place, .. } => ("resonance_frequency", Some(place)),
            Self::TransientDisplacement { place, .. } => ("transient_displacement", Some(place)),
            Self::TransientStress { place, .. } => ("transient_stress", Some(place)),
            Self::RmsDisplacement { place, .. } => ("rms_displacement", Some(place)),
            Self::RmsStress { place, .. } => ("rms_stress", Some(place)),
            Self::SpectrumDisplacement { place, .. } => ("spectrum_displacement", Some(place)),
            Self::SpectrumStress { place, .. } => ("spectrum_stress", Some(place)),
            Self::CriticalSpeed { .. } => ("critical_speed", None),
            Self::FatigueLifeCycles { place } => ("fatigue_life_cycles", place.as_ref()),
            Self::FatigueDamage { place } => ("fatigue_damage", place.as_ref()),
            Self::FatigueSafetyFactor { place } => ("fatigue_safety_factor", place.as_ref()),
            Self::Temperature { place, .. } => ("temperature", Some(place)),
            Self::HeatFlow {
                per_area: Some(true),
                ..
            } => ("heat_flux", None),
            Self::HeatFlow { .. } => ("heat_flow", None),
            Self::VolumeFlow { .. } => ("volume_flow", None),
            Self::PressureDrop { .. } => ("pressure_drop", None),
            Self::NusseltNumber { .. } => ("nusselt_number", None),
        };
        Measure {
            kind: kind.into(),
            place: place.map(|place| {
                match place {
                    Place::Point { .. } => "point",
                    Place::Region { statistic, .. } => match statistic {
                        Statistic::Mean => "mean",
                        Statistic::Minimum => "minimum",
                        Statistic::Maximum => "maximum",
                    },
                }
                .into()
            }),
        }
    }

    pub const fn unit(&self) -> &'static str {
        match self {
            Self::ModeI {
                release_rate: true, ..
            } => "J/m^2",
            Self::ModeI {
                release_rate: false,
                ..
            } => "Pa sqrt(m)",
            Self::NaturalFrequency { .. }
            | Self::ResonanceFrequency { .. }
            | Self::CriticalSpeed { .. } => "Hz",
            Self::ContinuumIndex { .. }
            | Self::JointUtilization { .. }
            | Self::VoidGrowth { .. }
            | Self::BucklingFactor { .. }
            | Self::PlasticStrain { .. }
            | Self::Strain { .. }
            | Self::CreepStrain { .. }
            | Self::FatigueDamage { .. }
            | Self::FatigueSafetyFactor { .. }
            | Self::NusseltNumber { .. } => "1",
            Self::FatigueLifeCycles { .. } => "cycles",
            Self::Displacement { .. }
            | Self::ResponseAmplitude { .. }
            | Self::TransientDisplacement { .. }
            | Self::RmsDisplacement { .. }
            | Self::SpectrumDisplacement { .. } => "m",
            Self::CylinderStrength { .. }
            | Self::Stress { .. }
            | Self::TransientStress { .. }
            | Self::RmsStress { .. }
            | Self::SpectrumStress { .. }
            | Self::PressureDrop { .. }
            | Self::ContactPressure { .. } => "Pa",
            Self::ReactionForce { .. } | Self::ContactForce { .. } | Self::BoltForce { .. } => "N",
            Self::Temperature { .. } => "K",
            Self::HeatFlow {
                per_area: Some(true),
                ..
            } => "W/m^2",
            Self::HeatFlow { .. } => "W",
            Self::VolumeFlow { .. } => "m³/s",
        }
    }

    pub(crate) fn heat_flow_value(&self, inward_power: f64, area: f64) -> f64 {
        let Self::HeatFlow {
            direction,
            symmetry_copies,
            per_area,
            ..
        } = self
        else {
            unreachable!("heat flow scaling applies to heat flow outputs");
        };
        let signed = if *direction == Some(HeatFlowDirection::Outward) {
            -inward_power
        } else {
            inward_power
        };
        if *per_area == Some(true) {
            signed / area
        } else {
            signed * f64::from(symmetry_copies.unwrap_or(1))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Place {
    Point {
        point_m: [f64; 3],
    },
    Region {
        region: RegionName,
        statistic: Statistic,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Statistic {
    Mean,
    Minimum,
    Maximum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorComponent {
    X,
    Y,
    Z,
    Magnitude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StressComponent {
    Xx,
    Yy,
    Zz,
    Xy,
    Yz,
    Zx,
    VonMises,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct EngineSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calculix: Option<CalculixSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_foam: Option<OpenFoamSettings>,
}

impl EngineSettings {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CalculixSettings {
    pub equation_solver: EquationSolver,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct OpenFoamSettings {
    pub iterations: u32,
    pub non_orthogonal_correctors: u32,
    pub pressure_relaxation: f64,
    pub velocity_relaxation: f64,
}
