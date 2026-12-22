use crate::{
    Evidence,
    flow::{FlowSetup, InletVelocity, PatchRole},
    flow_accuracy::{StraightDuct, straight_duct},
    geometry::*,
};
use isogaze_core::Dataset;
use serde::{Deserialize, Serialize};

const DIAMETERS_INSIDE: f64 = 2.;
const LEAST_REACH_IN_DIAMETERS: f64 = 0.5;
const REACH_IN_CELLS: f64 = 1.5;
const INLET_PLANE: &str = "The mean pressure on the inlet plane does not converge as the mesh is refined. A uniform inlet meets a wall at rest along the inlet edge, and the pressure there grows without limit as the cells shrink.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum InteriorPressureDrop {
    Measured {
        pressure_drop_pa: f64,
        distance_from_inlet_m: f64,
        hydraulic_diameter_m: f64,
        reason: String,
    },
    NotMeasured {
        reason: String,
    },
}

struct Sample {
    along: f64,
    extent: f64,
    volume: f64,
    pressure: f64,
}

pub(crate) fn behind_uniform_inlet(
    setup: &FlowSetup,
    dataset: &Dataset,
    evidence: &Evidence,
) -> Option<InteriorPressureDrop> {
    if !matches!(
        setup.inlet().role,
        PatchRole::Inlet {
            velocity: InletVelocity::Uniform(_),
            ..
        }
    ) {
        return None;
    }
    let missing = |detail: &str| {
        Some(InteriorPressureDrop::NotMeasured {
            reason: format!("{INLET_PLANE} No drop from inside the duct is given: {detail}."),
        })
    };
    let Some(duct) = straight_duct(setup) else {
        return missing("the duct is not straight");
    };
    let distance = DIAMETERS_INSIDE * duct.hydraulic_diameter;
    if distance >= duct.length {
        return missing("the duct is not longer than two hydraulic diameters");
    }
    let Some(pressure) = mean_pressure(dataset, &duct, distance) else {
        return missing("the cells near that section do not resolve the pressure along the duct");
    };
    let outlet = outlet_pressure(setup, evidence)?;
    Some(InteriorPressureDrop::Measured {
        pressure_drop_pa: pressure * setup.density_kg_m3 - outlet,
        distance_from_inlet_m: distance,
        hydraulic_diameter_m: duct.hydraulic_diameter,
        reason: format!(
            "{INLET_PLANE} This drop starts two hydraulic diameters inside, where the pressure does converge."
        ),
    })
}

fn outlet_pressure(setup: &FlowSetup, evidence: &Evidence) -> Option<f64> {
    let Evidence::Pipe { patches, .. } = evidence else {
        return None;
    };
    patches
        .iter()
        .find(|patch| patch.name == setup.outlet().name)?
        .mean_pressure_pa
}

fn mean_pressure(dataset: &Dataset, duct: &StraightDuct, distance: f64) -> Option<f64> {
    let samples = samples(dataset, duct)?;
    let cell = samples
        .iter()
        .filter(|sample| (sample.along - distance).abs() <= sample.extent)
        .map(|sample| sample.extent)
        .fold(0., f64::max);
    let reach = (LEAST_REACH_IN_DIAMETERS * duct.hydraulic_diameter).max(REACH_IN_CELLS * cell);
    let near: Vec<_> = samples
        .iter()
        .filter_map(|sample| {
            let offset = sample.along - distance;
            let weight = sample.volume * (1. - offset.abs() / reach);
            (weight > 0.).then_some((offset, weight, sample.pressure))
        })
        .collect();
    let sum = |term: fn(&(f64, f64, f64)) -> f64| near.iter().map(term).sum::<f64>();
    let weight = sum(|(_, w, _)| *w);
    let offset = sum(|(x, w, _)| w * x) / weight;
    let pressure = sum(|(_, w, p)| w * p) / weight;
    let spread: f64 = near.iter().map(|(x, w, _)| w * (x - offset).powi(2)).sum();
    let slope: f64 = near
        .iter()
        .map(|(x, w, p)| w * (x - offset) * (p - pressure))
        .sum::<f64>()
        / spread;
    let resolved = spread > weight * (COORDINATE_ROUNDING * reach).powi(2);
    let value = pressure - slope * offset;
    (resolved && value.is_finite()).then_some(value)
}

fn samples(dataset: &Dataset, duct: &StraightDuct) -> Option<Vec<Sample>> {
    let pressure = dataset.fields.iter().find(|field| field.name == "p")?;
    let mut start = 0;
    dataset
        .cells
        .types
        .iter()
        .zip(dataset.cells.offsets.iter())
        .enumerate()
        .map(|(cell, (&kind, &end))| {
            let corners: Vec<Vector> = dataset.cells.connectivity[start..end as usize]
                .iter()
                .map(|&point| dataset.points[point as usize])
                .collect();
            start = end as usize;
            let (volume, centre) = volume_and_centre(kind, &corners)?;
            let along = |point| dot(subtract(point, duct.start), duct.axis);
            let (low, high) = corners
                .iter()
                .map(|&corner| along(corner))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), x| {
                    (low.min(x), high.max(x))
                });
            Some(Sample {
                along: along(centre),
                extent: high - low,
                volume,
                pressure: pressure.values.value_f64(cell)?,
            })
        })
        .collect()
}

fn volume_and_centre(kind: u8, corners: &[Vector]) -> Option<(f64, Vector)> {
    let sides: &[&[usize]] = match (kind, corners.len()) {
        (10, 4) => &[&[0, 2, 1], &[0, 1, 3], &[1, 2, 3], &[2, 0, 3]],
        (12, 8) => &[
            &[0, 3, 2, 1],
            &[4, 5, 6, 7],
            &[0, 1, 5, 4],
            &[1, 2, 6, 5],
            &[2, 3, 7, 6],
            &[3, 0, 4, 7],
        ],
        (13, 6) => &[
            &[0, 1, 2],
            &[3, 5, 4],
            &[0, 3, 4, 1],
            &[1, 4, 5, 2],
            &[2, 5, 3, 0],
        ],
        (14, 5) => &[
            &[0, 3, 2, 1],
            &[0, 1, 4],
            &[1, 2, 4],
            &[2, 3, 4],
            &[3, 0, 4],
        ],
        _ => return None,
    };
    let hub = centroid(corners.iter().copied())?;
    let mut volume = 0.;
    let mut moment = [0.; 3];
    for side in sides {
        let points: Vec<_> = side.iter().map(|&corner| corners[corner]).collect();
        let (area, centre) = polygon_area_and_centre(&points);
        let part = dot(area, subtract(centre, hub)) / 3.;
        volume += part;
        moment = add(moment, scale(subtract(centre, hub), 0.75 * part));
    }
    if volume == 0. {
        return Some((0., hub));
    }
    Some((volume.abs(), add(hub, scale(moment, 1. / volume))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CaseDocument, Patch, PreparedCase, Template,
        flow::FlowMesh,
        flow_accuracy::tests::{export, swept_pipe},
        prepared::Setup,
        test_meshes,
    };
    use serde_json::Value;
    use std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    };

    const LENGTH: f64 = 0.03;
    const GRADIENT: f64 = 10.;

    fn flow(mesh: &Path, profile: &str) -> FlowSetup {
        let mut document: Value = serde_json::from_str(Template::LaminarPipe.document()).unwrap();
        document.as_object_mut().unwrap().remove("reference");
        document["boundaries"][0]["profile"] = profile.into();
        let document = CaseDocument::parse(document.to_string().as_bytes()).unwrap();
        let case = PreparedCase::new(document, Some(mesh), &Default::default()).unwrap();
        let Setup::Flow(flow) = case.setup else {
            unreachable!()
        };
        flow
    }

    fn tetrahedra(root: &Path, radius: f64, widen: f64) -> PathBuf {
        let mut mesh = test_meshes::pipe(radius, LENGTH, 6, 36);
        for [x, y, z] in &mut mesh.points {
            let factor = 1. + widen * *x / LENGTH;
            *y *= factor;
            *z *= factor;
        }
        test_meshes::write_poly_mesh(
            &mesh,
            root,
            ["inlet", "outlet", "wall"],
            "fluid",
            test_meshes::end_or_side(LENGTH),
        )
    }

    fn falling_pressure(setup: &FlowSetup) -> Dataset {
        let FlowMesh::External(mesh) = &setup.mesh else {
            unreachable!()
        };
        let cells = (0..mesh.face_count())
            .map(|face| mesh.face_cells(face).0 + 1)
            .max()
            .unwrap();
        let dataset = |value: &dyn Fn(usize) -> f64| {
            let values: String = (0..cells).map(|cell| format!("{} ", value(cell))).collect();
            let vtu = format!("<CellData><DataArray Name='p'>{values}</DataArray>");
            mesh.decomposed_dataset(1, &vtu, &[("p", 1)]).unwrap()
        };
        let duct = StraightDuct {
            start: [0.; 3],
            axis: [1., 0., 0.],
            length: LENGTH,
            hydraulic_diameter: 1.,
        };
        let mut centres = BTreeMap::<usize, (f64, f64)>::new();
        for piece in samples(&dataset(&|cell| cell as f64), &duct).unwrap() {
            let centre = centres.entry(piece.pressure as usize).or_default();
            centre.0 += piece.volume;
            centre.1 += piece.volume * piece.along;
        }
        dataset(&|cell| {
            let (volume, moment) = centres[&cell];
            GRADIENT * (LENGTH - moment / volume)
        })
    }

    fn drop_inside(mesh: &Path, profile: &str) -> Option<InteriorPressureDrop> {
        let setup = flow(mesh, profile);
        let evidence = Evidence::Pipe {
            patches: vec![Patch {
                name: "outlet".into(),
                faces: 1,
                area_m2: 1.,
                outward_flow_m3_s: None,
                mean_pressure_pa: Some(0.),
            }],
            pressure_drop_pa: 1.,
        };
        behind_uniform_inlet(&setup, &falling_pressure(&setup), &evidence)
    }

    #[test]
    fn a_uniform_inlet_gets_the_drop_from_two_diameters_inside() {
        let root = tempfile::tempdir().unwrap();
        let prisms = export(&swept_pipe(6, 7), root.path());
        let nodes = tempfile::tempdir().unwrap();
        for mesh in [prisms, tetrahedra(nodes.path(), 0.005, 0.)] {
            let Some(InteriorPressureDrop::Measured {
                pressure_drop_pa,
                distance_from_inlet_m,
                hydraulic_diameter_m,
                reason,
            }) = drop_inside(&mesh, "uniform")
            else {
                panic!()
            };
            assert!((hydraulic_diameter_m / 0.01 - 1.).abs() < 0.01);
            assert_eq!(distance_from_inlet_m, 2. * hydraulic_diameter_m);
            let expected = 1000. * GRADIENT * (LENGTH - distance_from_inlet_m);
            let across_one_diameter = 1000. * GRADIENT * hydraulic_diameter_m;
            assert!(
                (pressure_drop_pa - expected).abs() < 0.005 * across_one_diameter,
                "{pressure_drop_pa} {expected}"
            );
            assert!(reason.contains("does not converge"));
            assert_eq!(drop_inside(&mesh, "fully_developed"), None);
        }
    }

    #[test]
    fn a_duct_without_such_a_section_says_why() {
        for (radius, widen, reason) in [(0.008, 0., "not longer"), (0.005, 0.3, "not straight")] {
            let root = tempfile::tempdir().unwrap();
            let mesh = tetrahedra(root.path(), radius, widen);
            let Some(InteriorPressureDrop::NotMeasured { reason: found }) =
                drop_inside(&mesh, "uniform")
            else {
                panic!()
            };
            assert!(found.contains(reason), "{found}");
        }
    }
}
