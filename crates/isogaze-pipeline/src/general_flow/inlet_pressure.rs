use crate::{
    FlowCase, FlowCondition, GeneralCase, InletProfile, SolveError, general::Quantity,
    polymesh::PolyMesh,
};
use isogaze_verify::{CheckOutcome, ReportCheck, Verdict};
use std::collections::BTreeSet;

const EDGE: &str = "A uniform inlet meets a no-slip wall. Pressure at their shared edge is singular, so pressure loss from the inlet plane depends on the mesh.";
const ACTION: &str = "Use a fully developed inlet or measure pressure away from the inlet.";

pub(super) fn affected(case: &GeneralCase, flow: &FlowCase, mesh: &PolyMesh) -> Vec<String> {
    let mut outputs = Vec::new();
    for boundary in &flow.boundaries {
        if !matches!(
            boundary.condition,
            FlowCondition::VelocityInlet {
                profile: InletProfile::Uniform,
                ..
            }
        ) {
            continue;
        }
        let Some(inlet) = mesh.patch(&boundary.region) else {
            continue;
        };
        let pressure = case.outputs().iter().filter(|output| {
            matches!(&output.quantity,
            Quantity::PressureDrop{from,to} if from==&boundary.region || to==&boundary.region)
        });
        if pressure.clone().next().is_none() {
            continue;
        }
        let mut edges = BTreeSet::new();
        for face in inlet.faces.clone() {
            edges.extend(face_edges(mesh.face_corners(face)));
        }
        let touches_wall = flow
            .boundaries
            .iter()
            .filter(|wall| matches!(wall.condition, FlowCondition::NoSlipWall))
            .filter_map(|wall| mesh.patch(&wall.region))
            .flat_map(|wall| wall.faces.clone())
            .any(|face| face_edges(mesh.face_corners(face)).any(|edge| edges.contains(&edge)));
        if touches_wall {
            outputs.extend(pressure.map(|output| output.name.to_string()));
        }
    }
    outputs.sort();
    outputs.dedup();
    outputs
}

fn face_edges(nodes: &[usize]) -> impl Iterator<Item = [usize; 2]> + '_ {
    nodes
        .iter()
        .zip(nodes.iter().cycle().skip(1))
        .map(|(&a, &b)| [a.min(b), a.max(b)])
}

pub(super) fn allow_elmer(outputs: &[String]) -> Result<(), SolveError> {
    if outputs.is_empty() {
        return Ok(());
    }
    Err(SolveError::Unsupported(format!(
        "Elmer cannot verify {}. {EDGE} {ACTION}",
        outputs.join(", ")
    )))
}

pub(super) fn warning(
    outputs: &[String],
    studied: Option<&str>,
) -> Result<Option<ReportCheck>, SolveError> {
    let pending = outputs
        .iter()
        .filter(|id| Some(id.as_str()) != studied)
        .map(String::as_str)
        .collect::<Vec<_>>();
    if pending.is_empty() {
        return Ok(None);
    }
    Ok(Some(ReportCheck::new(
        "flow.inlet-pressure",
        1,
        "Check whether the pressure measurement uses a uniform inlet that shares a no-slip wall edge.",
        serde_json::json!({"outputs":pending}),
        CheckOutcome {
            verdict: Verdict::Warn,
            reason: format!(
                "{}: {EDGE} {ACTION} Check this output with a mesh study.",
                pending.join(", ")
            ),
            evidence: vec![],
        },
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CaseDocument, mesh_budget::MeshBudget};
    use std::path::Path;

    fn uniform_duct() -> Vec<String> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../fixtures/capabilities/laminar-flow-general/developed-rectangular-duct-aspect1",
        );
        let CaseDocument::General(case) = CaseDocument::read(&dir.join("case.json")).unwrap()
        else {
            unreachable!()
        };
        let token = Default::default();
        let mesh = PolyMesh::read(&dir.join("polyMesh"), &mut MeshBudget::new(&token)).unwrap();
        let mut input = case.as_duct_flow().unwrap();
        assert!(affected(&case, &input, &mesh).is_empty());
        for patch in &mut input.boundaries {
            if let FlowCondition::VelocityInlet { profile, .. } = &mut patch.condition {
                *profile = InletProfile::Uniform;
            }
        }
        let values = affected(&case, &input, &mesh);
        assert_eq!(values, ["pressure-loss"]);
        for patch in &mut input.boundaries {
            if matches!(patch.condition, FlowCondition::NoSlipWall) {
                patch.condition = FlowCondition::SlipWall;
            }
        }
        assert!(affected(&case, &input, &mesh).is_empty());
        values
    }

    #[test]
    fn elmer_rejects_pressure_on_a_uniform_inlet_at_a_fixed_wall() {
        let message = allow_elmer(&uniform_duct()).unwrap_err().to_string();
        assert!(message.contains("fully developed inlet"));
        assert!(message.contains("away from the inlet"));
        assert!(allow_elmer(&[]).is_ok());
    }

    #[test]
    fn openfoam_warns_until_the_same_output_has_a_mesh_study() {
        let values = uniform_duct();
        let check = warning(&values, None).unwrap().unwrap();
        assert_eq!(check.outcome.verdict, Verdict::Warn);
        assert!(warning(&values, Some("outlet-flow")).unwrap().is_some());
        assert!(warning(&values, Some("pressure-loss")).unwrap().is_none());
    }
}
