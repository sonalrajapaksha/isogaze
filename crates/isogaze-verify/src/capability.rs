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
    OrthotropicThermalElasticity,
    CreepAndRateDependence,
    RubberFoamViscoelastic,
    UserMaterialLaws,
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
        Self::OrthotropicThermalElasticity,
        Self::CreepAndRateDependence,
        Self::RubberFoamViscoelastic,
        Self::UserMaterialLaws,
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
            Self::OrthotropicThermalElasticity => "orthotropic-thermal-elasticity",
            Self::CreepAndRateDependence => "creep-and-rate-dependence",
            Self::RubberFoamViscoelastic => "rubber-foam-viscoelastic",
            Self::UserMaterialLaws => "user-material-laws",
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
