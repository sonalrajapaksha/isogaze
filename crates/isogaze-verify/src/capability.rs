use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    LinearStaticSolid,
    CrackOpening,
    LimitPressure,
    DuctileGrowth,
    JointTraction,
    LaminarDuctFlow,
    NaturalFrequencies,
    PrestressedModes,
    LinearBuckling,
    HarmonicResponse,
    TransientResponse,
    RandomVibration,
    ResponseSpectrum,
    LargeDisplacement,
    MetalPlasticity,
    FatigueLife,
    FatigueAdvanced,
    ReducedSections,
    SolidElements,
    LayeredComposites,
    SectionSolidJoints,
    ImperfectCollapse,
    SteadyConduction,
    TransientConduction,
    ThermalStress,
    LaminarFlowGeneral,
    NaturalConvection,
    LinearStaticAssembly,
    BondedFrictionlessContact,
    FrictionContact,
    BoltedJoints,
    OrthotropicThermalElasticity,
    CreepAndRateDependence,
    RubberFoamViscoelastic,
    UserMaterialLaws,
}

impl Capability {
    pub const ALL: [Self; 35] = [
        Self::LinearStaticSolid,
        Self::CrackOpening,
        Self::LimitPressure,
        Self::DuctileGrowth,
        Self::JointTraction,
        Self::LaminarDuctFlow,
        Self::NaturalFrequencies,
        Self::PrestressedModes,
        Self::LinearBuckling,
        Self::HarmonicResponse,
        Self::TransientResponse,
        Self::RandomVibration,
        Self::ResponseSpectrum,
        Self::LargeDisplacement,
        Self::MetalPlasticity,
        Self::FatigueLife,
        Self::FatigueAdvanced,
        Self::ReducedSections,
        Self::SolidElements,
        Self::LayeredComposites,
        Self::SectionSolidJoints,
        Self::ImperfectCollapse,
        Self::SteadyConduction,
        Self::TransientConduction,
        Self::ThermalStress,
        Self::LaminarFlowGeneral,
        Self::NaturalConvection,
        Self::LinearStaticAssembly,
        Self::BondedFrictionlessContact,
        Self::FrictionContact,
        Self::BoltedJoints,
        Self::OrthotropicThermalElasticity,
        Self::CreepAndRateDependence,
        Self::RubberFoamViscoelastic,
        Self::UserMaterialLaws,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::LinearStaticSolid => "linear-static-solid",
            Self::CrackOpening => "crack-opening",
            Self::LimitPressure => "limit-pressure",
            Self::DuctileGrowth => "ductile-growth",
            Self::JointTraction => "joint-traction",
            Self::LaminarDuctFlow => "laminar-duct-flow",
            Self::NaturalFrequencies => "natural-frequencies",
            Self::PrestressedModes => "prestressed-modes",
            Self::LinearBuckling => "linear-buckling",
            Self::HarmonicResponse => "harmonic-response",
            Self::TransientResponse => "transient-response",
            Self::RandomVibration => "random-vibration",
            Self::ResponseSpectrum => "response-spectrum",
            Self::LargeDisplacement => "large-displacement",
            Self::MetalPlasticity => "metal-plasticity",
            Self::FatigueLife => "fatigue-life",
            Self::FatigueAdvanced => "fatigue-advanced",
            Self::ReducedSections => "reduced-sections",
            Self::SolidElements => "solid-elements",
            Self::LayeredComposites => "layered-composites",
            Self::SectionSolidJoints => "section-solid-joints",
            Self::ImperfectCollapse => "imperfect-collapse",
            Self::SteadyConduction => "steady-conduction",
            Self::TransientConduction => "transient-conduction",
            Self::ThermalStress => "thermal-stress",
            Self::LaminarFlowGeneral => "laminar-flow-general",
            Self::NaturalConvection => "natural-convection",
            Self::LinearStaticAssembly => "linear-static-assembly",
            Self::BondedFrictionlessContact => "bonded-frictionless-contact",
            Self::FrictionContact => "friction-contact",
            Self::BoltedJoints => "bolted-joints",
            Self::OrthotropicThermalElasticity => "orthotropic-thermal-elasticity",
            Self::CreepAndRateDependence => "creep-and-rate-dependence",
            Self::RubberFoamViscoelastic => "rubber-foam-viscoelastic",
            Self::UserMaterialLaws => "user-material-laws",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::LinearStaticSolid => "Linear static solid",
            Self::CrackOpening => "Mode I stress intensity and energy release",
            Self::LimitPressure => "Cylinder limit load and shakedown",
            Self::DuctileGrowth => "Ductile void growth under proportional tension",
            Self::JointTraction => "Weld, adhesive and gasket tractions",
            Self::LaminarDuctFlow => "Laminar duct flow",
            Self::NaturalFrequencies => "Natural frequencies",
            Self::PrestressedModes => "Prestressed and rotating modes",
            Self::LinearBuckling => "Linear buckling",
            Self::HarmonicResponse => "Harmonic response",
            Self::TransientResponse => "Transient response",
            Self::RandomVibration => "Random vibration",
            Self::ResponseSpectrum => "Response spectrum",
            Self::LargeDisplacement => "Large displacement",
            Self::MetalPlasticity => "Metal plasticity",
            Self::FatigueLife => "Stress-life and strain-life fatigue",
            Self::FatigueAdvanced => "Multiaxial, weld and vibration fatigue",
            Self::ReducedSections => "Shells, beams, trusses and membranes",
            Self::SolidElements => "Linear and quadratic solids",
            Self::LayeredComposites => "Layered composites and first ply failure",
            Self::SectionSolidJoints => "Beam and shell connections to solids",
            Self::ImperfectCollapse => "Post-buckling and first collapse peak",
            Self::SteadyConduction => "Steady heat conduction",
            Self::TransientConduction => "Transient heat conduction",
            Self::ThermalStress => "Thermal stress",
            Self::LaminarFlowGeneral => "Laminar flow",
            Self::NaturalConvection => "Natural convection",
            Self::LinearStaticAssembly => "Linear static assembly",
            Self::BondedFrictionlessContact => "Bonded and frictionless contact",
            Self::FrictionContact => "Friction, large sliding and self contact",
            Self::BoltedJoints => "Bolt preload, joints and connectors",
            Self::OrthotropicThermalElasticity => "Orthotropic and thermal elasticity",
            Self::CreepAndRateDependence => "Creep and rate dependence",
            Self::RubberFoamViscoelastic => "Rubber, foam and viscoelasticity",
            Self::UserMaterialLaws => "User material laws",
        }
    }

    pub const fn is_flow(self) -> bool {
        matches!(
            self,
            Self::LaminarDuctFlow | Self::LaminarFlowGeneral | Self::NaturalConvection
        )
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|capability| capability.id() == id)
    }
}
