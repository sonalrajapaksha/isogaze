use isogaze_core::flow::{BoundaryFlow, FlowOpening, boundary_flow};

use crate::{CaseDocument, Evidence, FlowCondition, Patch, Physics, Problem};

pub(crate) fn for_result(case: &CaseDocument, evidence: &Evidence) -> Option<BoundaryFlow> {
    if let (CaseDocument::General(document), Evidence::General(general)) = (case, evidence) {
        let crate::general_evidence::AnalysisEvidence::Flow { patches, .. } = &general.details
        else {
            return None;
        };
        let flow = document.as_duct_flow().ok()?;
        return duct_openings(&flow, patches);
    }
    let Evidence::Pipe { patches, .. } = evidence else {
        return None;
    };
    let (inlet, outlet) = match case {
        CaseDocument::Structured(case) if matches!(case.physics, Physics::Pipe { .. }) => {
            ("inlet", "outlet")
        }
        CaseDocument::External(case) => {
            let Problem::LaminarPipeFlow(flow) = case.problem() else {
                return None;
            };
            return duct_openings(flow, patches);
        }
        CaseDocument::Structured(_) | CaseDocument::General(_) => return None,
    };
    from_patches(patches, inlet, outlet)
}

fn duct_openings(flow: &crate::FlowCase, patches: &[Patch]) -> Option<BoundaryFlow> {
    let mut inlets = flow
        .boundaries
        .iter()
        .filter(|patch| matches!(patch.condition, FlowCondition::VelocityInlet { .. }));
    let mut outlets = flow
        .boundaries
        .iter()
        .filter(|patch| matches!(patch.condition, FlowCondition::PressureOutlet { .. }));
    let inlet = inlets.next()?;
    let outlet = outlets.next()?;
    if inlets.next().is_some() || outlets.next().is_some() {
        return None;
    }
    from_patches(patches, inlet.region.as_str(), outlet.region.as_str())
}

pub(crate) fn from_patches(patches: &[Patch], inlet: &str, outlet: &str) -> Option<BoundaryFlow> {
    let opening = |name: &str| {
        let mut matches = patches.iter().filter(|patch| patch.name == name);
        let patch = matches.next()?;
        if matches.next().is_some() || patch.faces == 0 {
            return None;
        }
        Some(FlowOpening {
            name: patch.name.clone(),
            area_m2: patch.area_m2,
            mean_pressure_pa: patch.mean_pressure_pa?,
            outward_flow_m3_s: patch.outward_flow_m3_s,
        })
    };
    boundary_flow(opening(inlet)?, opening(outlet)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_openings_use_area_means_and_outward_flux() {
        let patches = [
            Patch {
                name: "feed".into(),
                faces: 2,
                area_m2: 4.,
                mean_pressure_pa: Some((1. * 10. + 3. * 30.) / 4.),
                outward_flow_m3_s: Some(-4.),
            },
            Patch {
                name: "drain".into(),
                faces: 1,
                area_m2: 5.,
                mean_pressure_pa: Some(5.),
                outward_flow_m3_s: Some(3.),
            },
        ];
        let balance = from_patches(&patches, "feed", "drain").unwrap();
        assert_eq!(balance.pressure_drop_pa, 20.);
        assert_eq!(balance.net_outward_flow_m3_s, Some(-1.));
        assert_eq!(balance.relative_imbalance, Some(0.25));
        assert_eq!(from_patches(&patches, "feed", "unknown"), None);
    }

    #[test]
    fn saved_developed_pipe_agrees_with_hagen_poiseuille() {
        let Some(path) = std::env::var_os("ISOGAZE_PIPE_RESULT") else {
            return;
        };
        let view = crate::read_solver_view(
            std::path::Path::new(&path),
            &isogaze_core::graph::CancellationToken::default(),
        )
        .unwrap();
        let balance = view.boundary_flow.unwrap();
        let radius: f64 = 0.005;
        let mean_speed = 0.002;
        let viscosity = 0.001;
        let length = 0.1;
        let exact_drop = 8. * viscosity * length * mean_speed / radius.powi(2);
        let exact_flow = std::f64::consts::PI * radius.powi(2) * mean_speed;
        assert!((balance.pressure_drop_pa / exact_drop - 1.).abs() < 0.005);
        assert!((balance.inlet.outward_flow_m3_s.unwrap() / exact_flow + 1.).abs() < 0.005);
        assert!((balance.outlet.outward_flow_m3_s.unwrap() / exact_flow - 1.).abs() < 0.005);
        assert!(balance.relative_imbalance.unwrap() < 1e-8);
    }
}
