use super::*;
use crate::{
    CaseError, MeshRegion, RegionKind, Solver,
    case::document::{AXES, distinct},
};
use std::mem::discriminant;

fn unsupported(detail: impl Into<String>) -> CaseError {
    CaseError::UnsupportedAnalysis(detail.into())
}

fn refused(step: &Step, detail: impl Into<String>) -> CaseError {
    CaseError::InvalidStep {
        step: format!("step {}", step.name),
        detail: detail.into(),
    }
}

fn unique<'a>(
    kind: &'static str,
    names: impl Iterator<Item = &'a RegionName>,
) -> Result<(), CaseError> {
    distinct(names).map_err(|error| match error {
        CaseError::DuplicateRegion { region } => CaseError::DuplicateName { kind, name: region },
        error => error,
    })
}

impl Analysis {
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Static { .. } => "static",
            Self::Frequency { .. } => "frequency",
            Self::Buckling { .. } => "buckling",
            Self::Harmonic { .. } => "harmonic",
            Self::Transient { .. } => "transient",
            Self::RandomVibration { .. } => "random vibration",
            Self::ResponseSpectrum { .. } => "response spectrum",
            Self::Fatigue { .. } => "fatigue",
            Self::SteadyHeat => "steady heat",
            Self::TransientHeat { .. } => "transient heat",
            Self::SteadyFlow => "steady flow",
            Self::NaturalConvection { .. } => "natural convection",
        }
    }

    pub const fn is_heat(&self) -> bool {
        matches!(self, Self::SteadyHeat | Self::TransientHeat { .. })
    }

    pub const fn is_flow(&self) -> bool {
        matches!(self, Self::SteadyFlow | Self::NaturalConvection { .. })
    }

    fn accepts(&self, condition: &ConditionKind) -> bool {
        use ConditionKind::*;
        match self {
            Self::Static { .. } => matches!(
                condition,
                Fixed { .. }
                    | Displacement { .. }
                    | SurfaceForce { .. }
                    | Moment { .. }
                    | Pressure { .. }
                    | Centrifugal { .. }
                    | Free
                    | UniformTemperature { .. }
            ),
            Self::Frequency { .. } => matches!(condition, Fixed { .. } | Free),
            Self::Buckling { .. } => {
                matches!(
                    condition,
                    Fixed { .. }
                        | UniformDisplacement { .. }
                        | SurfaceForce { .. }
                        | Pressure { .. }
                        | Free
                )
            }
            Self::Harmonic { .. } => {
                matches!(
                    condition,
                    SurfaceForce { .. } | Moment { .. } | Pressure { .. } | Free
                )
            }
            Self::Transient {
                method: TransientMethod::Direct,
                ..
            } => matches!(
                condition,
                Fixed { .. }
                    | Displacement { .. }
                    | SurfaceForce { .. }
                    | Moment { .. }
                    | Pressure { .. }
                    | Free
            ),
            Self::Transient {
                method: TransientMethod::Modal,
                ..
            } => matches!(
                condition,
                SurfaceForce { .. } | Moment { .. } | Pressure { .. } | Free
            ),
            Self::RandomVibration { .. } | Self::ResponseSpectrum { .. } | Self::Fatigue { .. } => {
                matches!(condition, Free)
            }
            Self::SteadyHeat | Self::TransientHeat { .. } => matches!(
                condition,
                Temperature { .. }
                    | HeatFlux { .. }
                    | Convection { .. }
                    | HeatSource { .. }
                    | Adiabatic
            ),
            Self::SteadyFlow => matches!(
                condition,
                VelocityInlet { .. }
                    | PressureOutlet { .. }
                    | NoSlipWall
                    | SlipWall
                    | MovingWall { .. }
                    | RotatingWall { .. }
            ),
            Self::NaturalConvection { .. } => matches!(
                condition,
                NoSlipWall | SlipWall | Temperature { .. } | HeatFlux { .. } | Adiabatic
            ),
        }
    }
}

impl ConditionKind {
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Fixed { .. } => "fixed",
            Self::UniformDisplacement { .. } => "uniform_displacement",
            Self::Displacement { .. } => "displacement",
            Self::SurfaceForce { .. } => "surface_force",
            Self::Moment { .. } => "moment",
            Self::Pressure { .. } => "pressure",
            Self::Centrifugal { .. } => "centrifugal",
            Self::Free => "free",
            Self::UniformTemperature { .. } => "uniform_temperature",
            Self::Temperature { .. } => "temperature",
            Self::HeatFlux { .. } => "heat_flux",
            Self::Convection { .. } => "convection",
            Self::HeatSource { .. } => "heat_source",
            Self::Adiabatic => "adiabatic",
            Self::VelocityInlet { .. } => "velocity_inlet",
            Self::PressureOutlet { .. } => "pressure_outlet",
            Self::NoSlipWall => "no_slip_wall",
            Self::SlipWall => "slip_wall",
            Self::MovingWall { .. } => "moving_wall",
            Self::RotatingWall { .. } => "rotating_wall",
        }
    }

    const fn is_heat(&self) -> bool {
        matches!(
            self,
            Self::Temperature { .. }
                | Self::HeatFlux { .. }
                | Self::Convection { .. }
                | Self::HeatSource { .. }
                | Self::Adiabatic
        )
    }

    const fn is_mechanical_load(&self) -> bool {
        matches!(
            self,
            Self::SurfaceForce { .. }
                | Self::Moment { .. }
                | Self::Pressure { .. }
                | Self::Centrifugal { .. }
        )
    }

    fn held_axes(&self) -> [bool; 3] {
        match self {
            Self::Fixed { axes } => *axes,
            Self::Displacement { displacement_m } => displacement_m.map(|value| value.is_some()),
            _ => [false; 3],
        }
    }

    fn contradicts(&self, other: &Self) -> bool {
        let both = |test: fn(&Self) -> bool| test(self) && test(other);
        let either = |test: fn(&Self) -> bool| test(self) || test(other);
        discriminant(self) == discriminant(other)
            || either(|kind| matches!(kind, Self::Free))
            || (both(Self::is_heat)
                && either(|kind| matches!(kind, Self::Temperature { .. } | Self::Adiabatic))
                && !either(|kind| matches!(kind, Self::HeatSource { .. })))
            || both(|kind| {
                matches!(
                    kind,
                    Self::VelocityInlet { .. }
                        | Self::PressureOutlet { .. }
                        | Self::NoSlipWall
                        | Self::SlipWall
                        | Self::MovingWall { .. }
                        | Self::RotatingWall { .. }
                )
            })
            || self
                .held_axes()
                .iter()
                .zip(other.held_axes())
                .any(|(a, b)| *a && b)
    }
}

impl GeneralCase {
    pub(super) fn checked(mut self) -> Result<Self, CaseError> {
        unique("materials", self.materials.iter().map(|m| &m.name))?;
        unique("bodies", self.bodies.iter().map(|b| &b.name))?;
        unique("steps", self.steps.iter().map(|s| &s.name))?;
        unique("outputs", self.outputs.iter().map(|o| &o.name))?;
        unique(
            "interactions",
            self.interactions.iter().filter_map(Interaction::name),
        )?;
        distinct(self.bodies.iter().flat_map(|body| &body.regions))?;
        for (index, body) in self.bodies.iter().enumerate() {
            self.require_name(
                format!("bodies[{index}].material"),
                &body.material,
                self.materials.iter().map(|m| &m.name),
            )?;
        }
        self.check_interactions()?;
        self.require_joined_bodies()?;
        self.capability = self.classify()?;
        for step in &self.steps {
            self.check_conditions(step)?;
            self.check_purpose(step)?;
        }
        self.check_materials()?;
        for output in &self.outputs {
            self.check_output(output)?;
        }
        self.check_engine()?;
        Ok(self)
    }

    fn require_name<'a>(
        &self,
        field: String,
        name: &RegionName,
        mut known: impl Iterator<Item = &'a RegionName>,
    ) -> Result<(), CaseError> {
        if known.any(|other| other == name) {
            Ok(())
        } else {
            Err(CaseError::UnknownName {
                field,
                name: name.to_string(),
            })
        }
    }

    fn require_joined_bodies(&self) -> Result<(), CaseError> {
        if self.is_assembly() {
            return Ok(());
        }
        let bonds: Vec<_> = self.interactions.iter().map(Interaction::bodies).collect();
        let mut joined = vec![&self.bodies[0].name];
        loop {
            let before = joined.len();
            for bond in &bonds {
                if bond.iter().any(|name| joined.contains(&name)) {
                    for name in *bond {
                        if !joined.contains(&name) {
                            joined.push(name);
                        }
                    }
                }
            }
            if joined.len() == before {
                break;
            }
        }
        match self
            .bodies
            .iter()
            .find(|body| !joined.contains(&&body.name))
        {
            None => Ok(()),
            Some(loose) => Err(unsupported(format!(
                "a case in which body {} has no bonded interaction, contact, bolt or joint that joins it to {}. Separate bodies",
                loose.name, self.bodies[0].name
            ))),
        }
    }

    fn classify(&self) -> Result<Capability, CaseError> {
        for (index, step) in self.steps.iter().enumerate() {
            let previous = index.checked_sub(1).map(|index| &self.steps[index].name);
            if step.after.as_ref() != previous {
                return Err(match (&step.after, previous) {
                    (None, Some(previous)) => refused(
                        step,
                        format!(
                            "it needs \"after\": \"{previous}\", because steps run in order and each one starts from the state of the step before it"
                        ),
                    ),
                    _ => refused(step, "\"after\" must name the step just before it"),
                });
            }
        }
        if self.is_assembly() {
            return self.assembly_capability();
        }
        let analyses: Vec<&Analysis> = self.steps.iter().map(|step| &step.analysis).collect();
        let is_plastic = self.has_plastic_material();
        let has_temperature = self.steps.iter().any(|step| {
            step.conditions
                .iter()
                .any(|c| matches!(c.kind, ConditionKind::UniformTemperature { .. }))
        });
        let is_small = |analysis: &Analysis| {
            matches!(
                analysis,
                Analysis::Static {
                    displacement: DisplacementTheory::Small,
                    ..
                }
            )
        };
        let capability = match analyses.as_slice() {
            all if all.iter().all(|a| matches!(a, Analysis::Static { .. })) => {
                let small = all.iter().filter(|analysis| is_small(analysis)).count();
                if small != 0 && small != all.len() {
                    return Err(unsupported(
                        "a mix of small and large displacement steps in one case",
                    ));
                }
                if has_temperature {
                    if small != 1 || all.len() != 1 || is_plastic {
                        return Err(unsupported(
                            "a uniform temperature together with large displacement, plasticity or several steps",
                        ));
                    }
                    Capability::ThermalStress
                } else if is_plastic {
                    Capability::MetalPlasticity
                } else if small == 0 {
                    Capability::LargeDisplacement
                } else if all.len() == 1 {
                    Capability::LinearStaticSolid
                } else {
                    return Err(unsupported(
                        "a series of linear static steps. Write one case for each load case. The series",
                    ));
                }
            }
            [
                Analysis::Frequency {
                    cyclic_symmetry: Some(_),
                    ..
                },
            ] => Capability::PrestressedModes,
            [Analysis::Frequency { .. }] => Capability::NaturalFrequencies,
            [
                Analysis::Static {
                    displacement: DisplacementTheory::Small,
                    ..
                },
                Analysis::Frequency { .. },
            ] => Capability::PrestressedModes,
            [Analysis::Buckling { .. }] => Capability::LinearBuckling,
            [Analysis::Frequency { .. }, Analysis::Harmonic { .. }] => Capability::HarmonicResponse,
            [Analysis::Harmonic { .. }] => {
                return Err(refused(
                    &self.steps[0],
                    "a harmonic step needs a frequency step before it, which gives its modes and supports",
                ));
            }
            [
                Analysis::Frequency { .. },
                Analysis::Transient {
                    method: TransientMethod::Modal,
                    ..
                },
            ] => Capability::TransientResponse,
            [
                Analysis::Transient {
                    method: TransientMethod::Direct,
                    ..
                },
            ] => Capability::TransientResponse,
            [
                Analysis::Transient {
                    method: TransientMethod::Modal,
                    ..
                },
            ] => {
                return Err(refused(
                    &self.steps[0],
                    "a modal transient step needs a frequency step before it, which gives its modes and supports",
                ));
            }
            [Analysis::Frequency { .. }, Analysis::RandomVibration { .. }] => {
                Capability::RandomVibration
            }
            [Analysis::RandomVibration { .. }] => {
                return Err(refused(
                    &self.steps[0],
                    "a random vibration step needs a frequency step before it, which gives its modes and supports",
                ));
            }
            [
                Analysis::Frequency { .. },
                Analysis::ResponseSpectrum { .. },
            ] => Capability::ResponseSpectrum,
            [Analysis::ResponseSpectrum { .. }] => {
                return Err(refused(
                    &self.steps[0],
                    "a response spectrum step needs a frequency step before it, which gives its modes and supports",
                ));
            }
            [
                Analysis::Static {
                    displacement: DisplacementTheory::Small,
                    ..
                },
                Analysis::Fatigue {
                    method: FatigueMethod::StressLife | FatigueMethod::StrainLife,
                    ..
                },
            ] => Capability::FatigueLife,
            [
                Analysis::Static {
                    displacement: DisplacementTheory::Small,
                    ..
                },
                Analysis::Fatigue {
                    method: FatigueMethod::MultiaxialCriticalPlane | FatigueMethod::WeldHotSpot,
                    ..
                },
            ] => Capability::FatigueAdvanced,
            [
                Analysis::Frequency { .. },
                Analysis::RandomVibration { .. },
                Analysis::Fatigue {
                    method: FatigueMethod::VibrationDirlik | FatigueMethod::VibrationNarrowBand,
                    ..
                },
            ] => Capability::FatigueAdvanced,
            [Analysis::Fatigue { .. }] => {
                return Err(refused(
                    &self.steps[0],
                    "a fatigue step needs a preceding static or random vibration step",
                ));
            }
            [Analysis::SteadyHeat] => Capability::SteadyConduction,
            [Analysis::TransientHeat { .. }] => Capability::TransientConduction,
            [heat, stress] if heat.is_heat() && is_small(stress) => Capability::ThermalStress,
            [Analysis::SteadyFlow] => Capability::LaminarFlowGeneral,
            [Analysis::NaturalConvection { .. }] => Capability::NaturalConvection,
            other => {
                let names: Vec<_> = other.iter().map(|analysis| analysis.name()).collect();
                return Err(unsupported(format!(
                    "the step sequence {}",
                    names.join(", then ")
                )));
            }
        };
        if is_plastic && capability != Capability::MetalPlasticity {
            return Err(unsupported(format!(
                "a plastic material in the analysis {}, which would ignore yielding. That combination",
                capability.id()
            )));
        }
        Ok(capability)
    }

    pub fn has_plastic_material(&self) -> bool {
        self.materials_in_use().any(|m| m.plastic.is_some())
    }

    fn materials_in_use(&self) -> impl Iterator<Item = &Material> {
        self.materials.iter().filter(|material| {
            self.bodies
                .iter()
                .any(|body| body.material == material.name)
        })
    }

    fn check_conditions(&self, step: &Step) -> Result<(), CaseError> {
        for (index, condition) in step.conditions.iter().enumerate() {
            let kind = &condition.kind;
            if !step.analysis.accepts(kind) {
                return Err(refused(
                    step,
                    match (&step.analysis, kind) {
                        (Analysis::Harmonic { .. }, ConditionKind::Fixed { .. }) => {
                            "the supports of a harmonic step come from its frequency step, so name them there".into()
                        }
                        (Analysis::Frequency { .. }, kind) if kind.is_mechanical_load() => {
                            "a load does not change the frequencies of a linear body, and prestress is not supported".into()
                        }
                        _ => format!(
                            "a {} step does not accept the condition {}",
                            step.analysis.name(),
                            kind.name()
                        ),
                    },
                ));
            }
            if let Target::Body(name) = &condition.target {
                self.require_name(
                    format!("the condition {} of step {}", kind.name(), step.name),
                    name,
                    self.bodies.iter().map(|body| &body.name),
                )?;
            }
            if !condition.history.is_empty()
                && !matches!(
                    step.analysis,
                    Analysis::TransientHeat { .. } | Analysis::Transient { .. }
                )
            {
                return Err(refused(
                    step,
                    "only a transient heat or transient dynamics step accepts a load history",
                ));
            }
            if let Some(other) = step.conditions[..index]
                .iter()
                .find(|other| other.target == condition.target && other.kind.contradicts(kind))
            {
                let target = match &condition.target {
                    Target::Region(name) => format!("region {name}"),
                    Target::Body(name) => format!("body {name}"),
                };
                return Err(refused(
                    step,
                    format!(
                        "{target} has the conditions {} and {}, which contradict each other",
                        other.kind.name(),
                        kind.name()
                    ),
                ));
            }
        }
        Ok(())
    }

    fn check_purpose(&self, step: &Step) -> Result<(), CaseError> {
        let has = |test: fn(&ConditionKind) -> bool| step.conditions.iter().any(|c| test(&c.kind));
        let require = |present: bool, detail: &str| {
            if present {
                Ok(())
            } else {
                Err(refused(step, detail))
            }
        };
        match &step.analysis {
            Analysis::Static { .. } => {
                let mut held = [false; 3];
                for condition in &step.conditions {
                    let axes = condition.kind.held_axes();
                    held = std::array::from_fn(|axis| held[axis] || axes[axis]);
                }
                if let Some((axis, _)) = AXES.iter().find(|(_, axis)| !held[*axis]) {
                    return Err(CaseError::UnderConstrained {
                        detail: format!("no region holds the {axis} axis in step {}", step.name),
                    });
                }
                let is_heated = step.after.as_ref().is_some_and(|name| {
                    self.step(name).is_some_and(|step| step.analysis.is_heat())
                });
                let moves = |kind: &ConditionKind| {
                    kind.is_mechanical_load()
                        || matches!(kind, ConditionKind::UniformTemperature { .. })
                        || matches!(kind, ConditionKind::Displacement { displacement_m } if displacement_m.iter().flatten().any(|value| *value != 0.))
                };
                require(
                    is_heated
                        || step.after.is_some()
                        || step.conditions.iter().any(|c| moves(&c.kind)),
                    "it has no load, no temperature and no displacement, so nothing happens",
                )
            }
            Analysis::Buckling { .. } => require(
                has(ConditionKind::is_mechanical_load),
                "it needs a surface force, a moment or a pressure",
            ),
            Analysis::Harmonic {
                base_acceleration, ..
            } => require(
                base_acceleration.is_some() || has(ConditionKind::is_mechanical_load),
                "it needs a surface force, a moment, a pressure or a base_acceleration",
            ),
            Analysis::Transient {
                method,
                base_acceleration,
                ..
            } => {
                if *method == TransientMethod::Direct {
                    let mut held = [false; 3];
                    for condition in &step.conditions {
                        let axes = condition.kind.held_axes();
                        held = std::array::from_fn(|axis| held[axis] || axes[axis]);
                    }
                    if let Some((axis, _)) = AXES.iter().find(|(_, axis)| !held[*axis]) {
                        return Err(CaseError::UnderConstrained {
                            detail: format!(
                                "no region holds the {axis} axis in step {}",
                                step.name
                            ),
                        });
                    }
                }
                require(
                    base_acceleration.is_some() || has(ConditionKind::is_mechanical_load),
                    "it needs a surface force, a moment, a pressure or a base_acceleration",
                )
            }
            Analysis::RandomVibration { .. }
            | Analysis::ResponseSpectrum { .. }
            | Analysis::Fatigue { .. } => Ok(()),
            Analysis::Frequency { .. } | Analysis::TransientHeat { .. } => Ok(()),
            Analysis::SteadyHeat => require(
                has(|kind| {
                    matches!(
                        kind,
                        ConditionKind::Temperature { .. } | ConditionKind::Convection { .. }
                    )
                }),
                "a steady temperature needs at least one region with a temperature or with convection, or it has no fixed level",
            ),
            Analysis::SteadyFlow => {
                let inlet = has(|kind| matches!(kind, ConditionKind::VelocityInlet { .. }));
                let outlet = has(|kind| matches!(kind, ConditionKind::PressureOutlet { .. }));
                let driven = has(|kind| {
                    matches!(kind,
                        ConditionKind::MovingWall { velocity_m_s } if *velocity_m_s != [0.; 3]
                    ) || matches!(kind, ConditionKind::RotatingWall { rad_s, .. } if *rad_s != 0.)
                });
                if !inlet && !outlet && driven {
                    return Ok(());
                }
                require(inlet, "it needs at least one velocity_inlet")?;
                require(outlet, "it needs at least one pressure_outlet")
            }
            Analysis::NaturalConvection { .. } => {
                require(
                    has(|kind| matches!(kind, ConditionKind::Temperature { .. })),
                    "it needs at least one wall with a temperature",
                )?;
                for condition in &step.conditions {
                    let on_region = |test: fn(&ConditionKind) -> bool| {
                        step.conditions
                            .iter()
                            .any(|other| other.target == condition.target && test(&other.kind))
                    };
                    require(
                        on_region(ConditionKind::is_heat) && on_region(|kind| !kind.is_heat()),
                        "each region needs a wall condition and a heat condition, such as no_slip_wall and adiabatic",
                    )?;
                }
                Ok(())
            }
        }
    }

    fn check_materials(&self) -> Result<(), CaseError> {
        let runs = |test: fn(&Analysis) -> bool| self.steps.iter().any(|s| test(&s.analysis));
        let is_mechanical = |analysis: &Analysis| !analysis.is_heat() && !analysis.is_flow();
        let has_transient = runs(|a| matches!(a, Analysis::TransientHeat { .. }));
        let has_modes =
            runs(|a| matches!(a, Analysis::Frequency { .. } | Analysis::Transient { .. }));
        let has_centrifugal = self.steps.iter().any(|step| {
            step.conditions
                .iter()
                .any(|c| matches!(c.kind, ConditionKind::Centrifugal { .. }))
        });
        let has_convection = runs(|a| matches!(a, Analysis::NaturalConvection { .. }));
        for material in self.materials_in_use() {
            if material.fluid.is_some() != self.capability.is_flow() {
                return Err(unsupported(if self.capability.is_flow() {
                    format!("the solid material {} in a flow step", material.name)
                } else {
                    format!("the fluid material {} in a step for solids", material.name)
                }));
            }
            let needs = [
                (
                    "elastic",
                    self.steps.iter().any(|s| is_mechanical(&s.analysis)),
                    material.elastic.is_some(),
                ),
                (
                    "density_kg_m3",
                    has_modes || has_transient || has_centrifugal || self.capability.is_flow(),
                    material.density_kg_m3.is_some(),
                ),
                (
                    "thermal",
                    runs(Analysis::is_heat),
                    material.thermal.is_some(),
                ),
                (
                    "thermal.specific_heat_j_kg_k",
                    has_transient,
                    material
                        .thermal
                        .is_some_and(|law| law.specific_heat_j_kg_k.is_some()),
                ),
                (
                    "expansion",
                    self.capability == Capability::ThermalStress,
                    material.expansion.is_some(),
                ),
                (
                    "fluid.prandtl_number",
                    has_convection,
                    material
                        .fluid
                        .is_some_and(|law| law.prandtl_number.is_some()),
                ),
                (
                    "fluid.volume_expansion_per_k",
                    has_convection,
                    material
                        .fluid
                        .is_some_and(|law| law.volume_expansion_per_k.is_some()),
                ),
            ];
            if let Some((property, ..)) = needs.iter().find(|(_, needed, given)| *needed && !given)
            {
                return Err(CaseError::MissingProperty {
                    material: material.name.to_string(),
                    property,
                    analysis: self.capability.id(),
                });
            }
        }
        for body in &self.bodies {
            if has_transient != body.initial_temperature_k.is_some() {
                return Err(CaseError::InvalidStep {
                    step: format!("body {}", body.name),
                    detail: if has_transient {
                        "a transient heat step needs its initial_temperature_k".into()
                    } else {
                        "only a transient heat step uses initial_temperature_k".into()
                    },
                });
            }
        }
        Ok(())
    }

    pub fn step_of(&self, output: &Output) -> &Step {
        output
            .step
            .as_ref()
            .and_then(|name| self.step(name))
            .unwrap_or_else(|| self.steps.last().expect("a parsed case has a step"))
    }

    fn check_output(&self, output: &Output) -> Result<(), CaseError> {
        if let Some(name) = &output.step {
            self.require_name(
                format!("the step of output {}", output.name),
                name,
                self.steps.iter().map(|step| &step.name),
            )?;
        }
        let step = self.step_of(output);
        let analysis = &step.analysis;
        let is_plastic = self.has_plastic_material();
        let is_static = matches!(analysis, Analysis::Static { .. });
        let fits = match &output.quantity {
            Quantity::NaturalFrequency { mode } => {
                matches!(analysis, Analysis::Frequency { modes, .. } if mode <= modes)
            }
            Quantity::BucklingFactor { mode } => {
                matches!(analysis, Analysis::Buckling { modes } if mode <= modes)
            }
            Quantity::Displacement { .. }
            | Quantity::Stress { .. }
            | Quantity::ReactionForce { .. } => matches!(analysis, Analysis::Static { .. }),
            Quantity::PlasticStrain { .. } => is_plastic,
            Quantity::ContactForce { contact, .. } => {
                self.require_name(
                    format!("the contact of output {}", output.name),
                    contact,
                    self.contacts().map(|contact| &contact.name),
                )?;
                is_static
            }
            Quantity::ContactPressure { .. } => is_static && self.contacts().next().is_some(),
            Quantity::BoltForce { bolt } => {
                self.require_name(
                    format!("the bolt of output {}", output.name),
                    bolt,
                    self.bolts().map(|bolt| &bolt.name),
                )?;
                is_static
            }
            Quantity::ResponseAmplitude { frequency_hz, .. } => {
                matches!(analysis, Analysis::Harmonic { from_hz, to_hz, .. }
                    if frequency_hz.is_none_or(|hz| (*from_hz..=*to_hz).contains(&hz)))
            }
            Quantity::ResonanceFrequency { .. } => matches!(analysis, Analysis::Harmonic { .. }),
            Quantity::TransientDisplacement { time_s, .. }
            | Quantity::TransientStress { time_s, .. } => matches!(
                analysis,
                Analysis::Transient { duration_s, .. } if time_s.is_none_or(|t| t <= *duration_s)
            ),
            Quantity::RmsDisplacement { .. } | Quantity::RmsStress { .. } => {
                matches!(analysis, Analysis::RandomVibration { .. })
            }
            Quantity::SpectrumDisplacement { .. } | Quantity::SpectrumStress { .. } => {
                matches!(analysis, Analysis::ResponseSpectrum { .. })
            }
            Quantity::CriticalSpeed { mode } => {
                matches!(analysis, Analysis::Frequency { modes, .. } if mode <= modes)
            }
            Quantity::FatigueLifeCycles { .. }
            | Quantity::FatigueDamage { .. }
            | Quantity::FatigueSafetyFactor { .. } => matches!(analysis, Analysis::Fatigue { .. }),
            Quantity::Temperature { time_s, .. } => match analysis {
                Analysis::TransientHeat { duration_s, .. } => {
                    time_s.is_none_or(|time| time <= *duration_s)
                }
                Analysis::SteadyHeat | Analysis::NaturalConvection { .. } => time_s.is_none(),
                _ => false,
            },
            Quantity::HeatFlow { time_s, .. } => match analysis {
                Analysis::TransientHeat { duration_s, .. } => {
                    time_s.is_none_or(|time| time <= *duration_s)
                }
                Analysis::SteadyHeat | Analysis::NaturalConvection { .. } => time_s.is_none(),
                _ => false,
            },
            Quantity::VolumeFlow { .. } | Quantity::PressureDrop { .. } => {
                matches!(analysis, Analysis::SteadyFlow)
            }
            Quantity::NusseltNumber { .. } => {
                matches!(analysis, Analysis::NaturalConvection { .. })
            }
        };
        if fits {
            Ok(())
        } else {
            Err(refused(
                step,
                format!(
                    "output {} asks for a quantity, mode, time or frequency that a {} step does not give",
                    output.name,
                    analysis.name()
                ),
            ))
        }
    }

    fn check_engine(&self) -> Result<(), CaseError> {
        let foreign = match self.solver() {
            Solver::Calculix => self.engine.open_foam.map(|_| "open_foam"),
            Solver::OpenFoam => self.engine.calculix.map(|_| "calculix"),
            Solver::Elmer => {
                unreachable!("engine settings describe the case before route selection")
            }
        };
        match foreign {
            None => Ok(()),
            Some(name) => Err(CaseError::InvalidStep {
                step: format!("engine.{name}"),
                detail: format!("the analysis {} does not use it", self.capability.id()),
            }),
        }
    }

    pub fn solver(&self) -> Solver {
        if self.capability.is_flow() {
            Solver::OpenFoam
        } else {
            Solver::Calculix
        }
    }

    pub fn check_regions(&self, available: &[MeshRegion]) -> Result<(), CaseError> {
        distinct(available.iter().map(|region| &region.name))?;
        let volumes: Vec<_> = self.bodies.iter().flat_map(|b| &b.regions).collect();
        let surfaces: Vec<_> = self
            .steps
            .iter()
            .flat_map(|step| &step.conditions)
            .filter_map(|condition| match &condition.target {
                Target::Region(name) => Some(name),
                Target::Body(_) => None,
            })
            .collect();
        let joined: Vec<_> = self
            .interactions
            .iter()
            .flat_map(Interaction::surfaces)
            .collect();
        let used = volumes
            .iter()
            .map(|name| (*name, Some(RegionKind::Volume)))
            .chain(
                surfaces
                    .iter()
                    .map(|name| (*name, Some(RegionKind::Boundary))),
            )
            .chain(
                joined
                    .iter()
                    .map(|name| (*name, Some(RegionKind::Boundary))),
            )
            .chain(
                self.outputs
                    .iter()
                    .flat_map(|output| output.quantity.regions())
                    .map(|name| (name, None)),
            );
        for (name, expected) in used {
            let found = available
                .iter()
                .find(|region| region.name == *name)
                .ok_or_else(|| CaseError::UnknownRegion {
                    region: name.to_string(),
                })?
                .kind;
            if let Some(expected) = expected
                && found != expected
            {
                return Err(CaseError::RegionKindMismatch {
                    region: name.to_string(),
                    expected,
                    found,
                });
            }
        }
        for region in available {
            let name = region.name.to_string();
            match region.kind {
                RegionKind::Boundary
                    if !surfaces.contains(&&region.name) && !joined.contains(&&region.name) =>
                {
                    return Err(CaseError::MissingCondition { region: name });
                }
                RegionKind::Volume if !volumes.contains(&&region.name) => {
                    return Err(CaseError::MissingMaterial { region: name });
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl Quantity {
    pub fn place(&self) -> Option<&Place> {
        match self {
            Self::Displacement { place, .. }
            | Self::Stress { place, .. }
            | Self::PlasticStrain { place }
            | Self::ContactPressure { place }
            | Self::ResponseAmplitude { place, .. }
            | Self::ResonanceFrequency { place, .. }
            | Self::TransientDisplacement { place, .. }
            | Self::TransientStress { place, .. }
            | Self::RmsDisplacement { place, .. }
            | Self::RmsStress { place, .. }
            | Self::SpectrumDisplacement { place, .. }
            | Self::SpectrumStress { place, .. }
            | Self::Temperature { place, .. } => Some(place),
            Self::FatigueLifeCycles { place }
            | Self::FatigueDamage { place }
            | Self::FatigueSafetyFactor { place } => place.as_ref(),
            _ => None,
        }
    }

    pub fn regions(&self) -> Vec<&RegionName> {
        match self {
            Self::ReactionForce { region, .. }
            | Self::HeatFlow { region, .. }
            | Self::VolumeFlow { region }
            | Self::NusseltNumber { region, .. } => vec![region],
            Self::PressureDrop { from, to } => vec![from, to],
            _ => match self.place() {
                Some(Place::Region { region, .. }) => vec![region],
                _ => Vec::new(),
            },
        }
    }
}
