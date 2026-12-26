pub mod buckling;
pub mod contact;
pub mod dynamics;
pub mod fatigue;
pub mod flow;
pub mod frequency;
pub mod harmonic;
pub mod materials;
pub mod nonlinear;
mod shared;
pub mod statics;
pub mod thermal;

pub use shared::{
    ExpectedValue, MomentBalance, expected_values, finite_element_mesh, finite_volume_mesh,
    mode_resolution, moment_balance, solver_finished,
};

use crate::{
    Capability, CheckOutcome, Coverage, ReportCheck, ReportError, ResultIdentity, ResultKind,
    SolverProvenance, Verdict, VerificationReport,
};
use serde::Serialize;

pub const EXPECTED_VALUES_CHECK: &str = "analysis.expected-values";
const SHARED_CHECKS: [&str; 3] = [
    "analysis.solver-finished",
    "analysis.mesh-quality",
    EXPECTED_VALUES_CHECK,
];

impl Capability {
    pub const fn own_checks(self) -> &'static [&'static str] {
        match self {
            Self::LinearStaticSolid | Self::SolidElements => &[
                "statics.force-balance",
                "statics.moment-balance",
                "statics.small-displacement",
                "statics.elastic-yield",
            ],
            Self::NaturalFrequencies => &[
                "frequency.rigid-body-modes",
                "frequency.effective-mass",
                "frequency.enough-modes",
                "frequency.mesh-resolution",
            ],
            Self::PrestressedModes => &[
                "frequency.rigid-body-modes",
                "frequency.effective-mass",
                "frequency.enough-modes",
                "frequency.mesh-resolution",
                "prestressed.preload-equilibrium",
                "prestressed.critical-speed-margin",
            ],
            Self::LargeDisplacement => &[
                "nonlinear.force-balance",
                "nonlinear.moment-balance",
                "nonlinear.element-distortion",
                "nonlinear.mesh-resolution",
                "large-displacement.small-strain",
            ],
            Self::ImperfectCollapse => &["collapse.bracket", "collapse.imperfection"],
            Self::SectionSolidJoints => &["joints.cut-force", "joints.equilibrium"],
            Self::ReducedSections | Self::LayeredComposites => {
                &["sections.support-reaction", "sections.section-match"]
            }
            Self::MetalPlasticity => &[
                "nonlinear.force-balance",
                "nonlinear.moment-balance",
                "nonlinear.element-distortion",
                "nonlinear.mesh-resolution",
                "plasticity.curve-range",
                "plasticity.small-theory",
            ],
            Self::HarmonicResponse => &[
                "frequency.effective-mass",
                "harmonic.modes-cover-range",
                "harmonic.missing-modes",
                "harmonic.mesh-resolution",
                "harmonic.damping-source",
                "harmonic.small-amplitude",
            ],
            Self::TransientResponse => &[
                "transient.time-step",
                "transient.damping-source",
                "transient.energy-balance",
                "transient.modes-cover-range",
                "transient.small-displacement",
            ],
            Self::RandomVibration => &[
                "frequency.effective-mass",
                "random.modes-cover-range",
                "random.damping-source",
                "random.psd-positive",
                "random.small-amplitude",
            ],
            Self::ResponseSpectrum => &[
                "frequency.effective-mass",
                "spectrum.modes-cover-range",
                "spectrum.damping-source",
                "spectrum.effective-mass-fraction",
                "spectrum.small-amplitude",
            ],
            Self::FatigueLife | Self::FatigueAdvanced => &[
                "fatigue.singular-corner",
                "fatigue.curve-source",
                "fatigue.surface-size-source",
                "fatigue.scatter-reported",
            ],
            Self::LinearBuckling => &[
                "buckling.load-direction",
                "buckling.movement-before-buckling",
                "buckling.yield-before-buckling",
                "buckling.mesh-resolution",
                "buckling.linear-value-alone",
            ],
            Self::SteadyConduction => &[
                "thermal.positive-temperature",
                "thermal.energy-balance",
                "thermal.radiation-screen",
                "thermal.material-temperature",
            ],
            Self::TransientConduction => &[
                "thermal.positive-temperature",
                "thermal.energy-balance",
                "thermal.radiation-screen",
                "thermal.material-temperature",
                "thermal.final-time",
            ],
            Self::ThermalStress => &[
                "thermal.positive-temperature",
                "thermal.energy-balance",
                "thermal.radiation-screen",
                "thermal.material-temperature",
                "thermal.mechanical-balance",
            ],
            Self::LaminarFlowGeneral => &[
                "analysis.flow-mass-balance",
                "analysis.flow-convergence",
                "flow.mesh-resolution",
                "flow.output-settled",
            ],
            Self::NaturalConvection => &[
                "flow.mesh-resolution",
                "flow.output-settled",
                "analysis.convection-heat-balance",
                "analysis.convection-convergence",
            ],
            Self::LinearStaticAssembly
            | Self::BondedFrictionlessContact
            | Self::FrictionContact => &[
                "nonlinear.force-balance",
                "nonlinear.moment-balance",
                "nonlinear.element-distortion",
                "nonlinear.mesh-resolution",
                "contact.pair-forces",
                "contact.stabilisation",
                "contact.open-pairs",
                "contact.penetration",
                "contact.missing-pair",
                "contact.small-sliding",
                "contact.pressure-resolution",
            ],
            Self::BoltedJoints => &[
                "nonlinear.force-balance",
                "nonlinear.moment-balance",
                "nonlinear.element-distortion",
                "nonlinear.mesh-resolution",
                "contact.pair-forces",
                "contact.stabilisation",
                "contact.open-pairs",
                "contact.penetration",
                "contact.missing-pair",
                "contact.small-sliding",
                "contact.pressure-resolution",
                "bolt.preload",
                "bolt.strength",
                "bolt.low-preload",
            ],
            Self::OrthotropicThermalElasticity => &[
                "statics.force-balance",
                "statics.moment-balance",
                "statics.small-displacement",
                "material.elastic-stability",
            ],
            Self::CreepAndRateDependence => &[
                "nonlinear.force-balance",
                "nonlinear.moment-balance",
                "nonlinear.element-distortion",
                "creep.time-resolution",
            ],
            Self::RubberFoamViscoelastic => &[
                "nonlinear.force-balance",
                "nonlinear.moment-balance",
                "nonlinear.element-distortion",
                "hyperelastic.stability",
            ],
            Self::UserMaterialLaws => &[
                "nonlinear.force-balance",
                "nonlinear.moment-balance",
                "nonlinear.element-distortion",
                "user-material.sandbox",
            ],
            _ => &[],
        }
    }

    pub fn required_checks(self) -> impl Iterator<Item = &'static str> {
        SHARED_CHECKS
            .into_iter()
            .chain(self.own_checks().iter().copied())
    }
}

impl ReportCheck {
    pub fn new(
        id: &'static str,
        version: u32,
        method: &'static str,
        thresholds: impl Serialize,
        outcome: CheckOutcome,
    ) -> Result<Self, ReportError> {
        Ok(Self {
            id: id.into(),
            version,
            method: method.into(),
            thresholds: serde_json::to_value(thresholds)?,
            outcome,
        })
    }
}

impl VerificationReport {
    pub fn of_analysis(
        capability: Capability,
        result: ResultIdentity,
        provenance: SolverProvenance,
        checks: Vec<ReportCheck>,
        limitations: Vec<String>,
    ) -> Result<Self, ReportError> {
        crate::report::require_identity(&result, &provenance)?;
        let coverage = Coverage {
            not_applicable_checks: checks
                .iter()
                .filter(|check| check.outcome.verdict == Verdict::NotApplicable)
                .map(|check| check.id.clone())
                .collect(),
            limitations: std::iter::once(crate::report::SCOPE_OF_CHECKS.into())
                .chain(limitations)
                .collect(),
        };
        let report = Self {
            schema_version: crate::report::REPORT_VERSION,
            kind: ResultKind::Analysis(capability),
            result,
            provenance,
            verdict: crate::report::worst(&checks),
            checks,
            coverage,
            plots: Vec::new(),
            mesh_quality_override: None,
            capability: None,
        };
        report.validate()?;
        Ok(report)
    }
}
