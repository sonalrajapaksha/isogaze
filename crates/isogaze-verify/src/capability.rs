use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Capability {
    LinearStaticSolid,
    LaminarDuctFlow,
    NaturalFrequencies,
    LinearBuckling,
    HarmonicResponse,
    LargeDisplacement,
    MetalPlasticity,
    SteadyConduction,
    TransientConduction,
    ThermalStress,
    LaminarFlowGeneral,
    NaturalConvection,
    LinearStaticAssembly,
    BondedFrictionlessContact,
    FrictionContact,
    BoltedJoints,
}

impl Capability {
    pub const ALL: [Self; 16] = [
        Self::LinearStaticSolid,
        Self::LaminarDuctFlow,
        Self::NaturalFrequencies,
        Self::LinearBuckling,
        Self::HarmonicResponse,
        Self::LargeDisplacement,
        Self::MetalPlasticity,
        Self::SteadyConduction,
        Self::TransientConduction,
        Self::ThermalStress,
        Self::LaminarFlowGeneral,
        Self::NaturalConvection,
        Self::LinearStaticAssembly,
        Self::BondedFrictionlessContact,
        Self::FrictionContact,
        Self::BoltedJoints,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::LinearStaticSolid => "linear-static-solid",
            Self::LaminarDuctFlow => "laminar-duct-flow",
            Self::NaturalFrequencies => "natural-frequencies",
            Self::LinearBuckling => "linear-buckling",
            Self::HarmonicResponse => "harmonic-response",
            Self::LargeDisplacement => "large-displacement",
            Self::MetalPlasticity => "metal-plasticity",
            Self::SteadyConduction => "steady-conduction",
            Self::TransientConduction => "transient-conduction",
            Self::ThermalStress => "thermal-stress",
            Self::LaminarFlowGeneral => "laminar-flow-general",
            Self::NaturalConvection => "natural-convection",
            Self::LinearStaticAssembly => "linear-static-assembly",
            Self::BondedFrictionlessContact => "bonded-frictionless-contact",
            Self::FrictionContact => "friction-contact",
            Self::BoltedJoints => "bolted-joints",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::LinearStaticSolid => "Linear static solid",
            Self::LaminarDuctFlow => "Laminar duct flow",
            Self::NaturalFrequencies => "Natural frequencies",
            Self::LinearBuckling => "Linear buckling",
            Self::HarmonicResponse => "Harmonic response",
            Self::LargeDisplacement => "Large displacement",
            Self::MetalPlasticity => "Metal plasticity",
            Self::SteadyConduction => "Steady heat conduction",
            Self::TransientConduction => "Transient heat conduction",
            Self::ThermalStress => "Thermal stress",
            Self::LaminarFlowGeneral => "Laminar flow",
            Self::NaturalConvection => "Natural convection",
            Self::LinearStaticAssembly => "Linear static assembly",
            Self::BondedFrictionlessContact => "Bonded and frictionless contact",
            Self::FrictionContact => "Friction, large sliding and self contact",
            Self::BoltedJoints => "Bolt preload, joints and connectors",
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
