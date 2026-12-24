use crate::{
    CaseDocument, Evidence, PreparedCase, Solution,
    capability::engine,
    flow::{FlowMesh, FlowSetup},
    flow_accuracy,
    prepared::Setup,
    solid::{Elements, SolidSetup},
    verification::declared_volume_flow,
};
use isogaze_verify::{
    Capability, CapabilityUse, Conditions, Covered, FlowElement, FlowPattern, Measure, Parameter,
    ReferenceBeam,
};

use std::collections::BTreeMap;

impl PreparedCase {
    pub(crate) fn capability_id(&self) -> &'static str {
        match (&self.document, &self.setup) {
            (CaseDocument::General(case), _) => case.capability(),
            (_, Setup::Flow(_)) => Capability::LaminarDuctFlow,
            (_, Setup::Solid(_) | Setup::General(_)) => Capability::LinearStaticSolid,
        }
        .id()
    }

    pub(crate) fn conditions(&self) -> Conditions {
        match &self.setup {
            Setup::Flow(flow) => flow_conditions(flow),
            Setup::Solid(solid) => solid_conditions(solid),
            Setup::General(connector) => connector.conditions(),
        }
    }

    pub fn capability_use(&self) -> CapabilityUse {
        CapabilityUse {
            capability: self.capability_id().into(),
            engine: self.solver().engine(),
            conditions: self.conditions(),
            outputs: self.measures(),
        }
    }

    pub(crate) fn capability_used_by(&self, solution: &Solution) -> CapabilityUse {
        let provenance = &solution.provenance;
        let mut used = CapabilityUse {
            engine: engine(provenance.solver, &provenance.version, &provenance.image),
            ..self.capability_use()
        };
        if let (Setup::General(connector), Evidence::General(evidence)) =
            (&self.setup, &solution.evidence)
        {
            used.conditions
                .parameters
                .extend(connector.reached(evidence));
        }
        used
    }

    fn measures(&self) -> BTreeMap<String, Measure> {
        let CaseDocument::General(case) = &self.document else {
            return BTreeMap::new();
        };
        case.outputs()
            .iter()
            .map(|output| (output.name.to_string(), output.quantity.measure()))
            .collect()
    }
}

fn conditions<const S: usize, const P: usize>(
    setting: [(&str, &str); S],
    parameters: [(&str, f64, Covered); P],
) -> Conditions {
    Conditions {
        setting: setting
            .map(|(name, value)| (name.into(), value.into()))
            .into(),
        parameters: parameters
            .map(|(name, value, covered)| (name.into(), Parameter::new(value, "1", covered)))
            .into(),
        ..Conditions::default()
    }
}

fn not_comparable(mut conditions: Conditions, reason: &str) -> Conditions {
    conditions.not_comparable = Some(reason.into());
    conditions
}

fn flow_conditions(flow: &FlowSetup) -> Conditions {
    if let FlowMesh::Wedge {
        radius_m,
        length_m,
        axial_cells,
        radial_cells,
    } = flow.mesh
    {
        let sector = 0.5 * radius_m.powi(2) * 5_f64.to_radians().sin();
        let speed = declared_volume_flow(flow) / sector;
        return conditions(
            [("shape", "straight round pipe"), ("mesh", "wedge")],
            [
                (
                    "reynolds_number",
                    2. * radius_m * speed / flow.kinematic_viscosity_m2_s,
                    Covered::Between,
                ),
                (
                    "length_to_diameter",
                    length_m / (2. * radius_m),
                    Covered::AtLeastSmallest,
                ),
                (
                    "axial_cells",
                    f64::from(axial_cells),
                    Covered::AtLeastSmallest,
                ),
                (
                    "radial_cells",
                    f64::from(radial_cells),
                    Covered::AtLeastSmallest,
                ),
            ],
        );
    }
    let Some(inputs) = flow_accuracy::inputs(flow, declared_volume_flow(flow)) else {
        return not_comparable(
            conditions([("shape", "duct")], []),
            "the inlet or outlet of the duct could not be measured",
        );
    };
    let shape = match inputs.pattern {
        FlowPattern::DevelopedStraightPipe => "straight round pipe, developed inlet",
        FlowPattern::DevelopedOtherSection => "straight duct of another section, developed inlet",
        FlowPattern::UniformInlet => "straight duct, uniform inlet",
        FlowPattern::VaryingSection => "duct",
    };
    let mesh = match inputs.element {
        FlowElement::SweptPrisms => "swept prisms",
        FlowElement::Tetrahedra => "tetrahedra",
        FlowElement::MedianDual => "median dual of tetrahedra",
        FlowElement::Other => "other cells",
    };
    let mut found = conditions(
        [("shape", shape), ("mesh", mesh)],
        [
            ("reynolds_number", inputs.reynolds_number, Covered::Between),
            (
                "cells_across_section",
                inputs.cells_across_section,
                Covered::AtLeastSmallest,
            ),
        ],
    );
    if let Some(duct) = flow_accuracy::straight_duct(flow) {
        found.parameters.insert(
            "length_to_diameter".into(),
            Parameter::new(
                duct.length / duct.hydraulic_diameter,
                "1",
                Covered::AtLeastSmallest,
            ),
        );
    }
    if inputs.pattern == FlowPattern::VaryingSection {
        return not_comparable(found, "the duct is not shown to be straight");
    }
    found
}

fn solid_conditions(solid: &SolidSetup) -> Conditions {
    let mesh = match solid.elements {
        Elements::Hexahedra(_) => "linear hexahedra",
        Elements::QuadraticHexahedra(_) => "quadratic hexahedra",
        Elements::QuadraticTetrahedra(_) => "quadratic tetrahedra",
    };
    let shape = |beam: &ReferenceBeam| {
        [
            (
                "length_to_height",
                beam.length_m / beam.height_m,
                Covered::Between,
            ),
            (
                "width_to_height",
                beam.width_m / beam.height_m,
                Covered::Between,
            ),
            ("poisson_ratio", beam.poisson_ratio, Covered::Between),
        ]
    };
    const CLAMPED_BEAM: &str = "clamped rectangular beam, force across the free end";
    if let Some(accuracy) = &solid.accuracy {
        let mut found = conditions(
            [("shape", CLAMPED_BEAM), ("mesh", mesh)],
            shape(&accuracy.beam),
        );
        found.parameters.insert(
            "elements_through_thinnest_side".into(),
            Parameter::new(
                accuracy.thinnest_side_to_longest_edge,
                "1",
                Covered::AtLeastSmallest,
            ),
        );
        return found;
    }
    match &solid.reference_beam {
        Some(beam) if matches!(solid.elements, Elements::Hexahedra(_)) => {
            conditions([("shape", CLAMPED_BEAM), ("mesh", mesh)], shape(beam))
        }
        _ => not_comparable(
            conditions([("shape", "solid"), ("mesh", mesh)], []),
            "the part is not a clamped rectangular beam with a force across its free end",
        ),
    }
}
