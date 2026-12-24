use crate::{
    Evidence,
    flow::{FlowMesh, FlowSetup, InletVelocity, PatchRole},
    flow_accuracy::{StraightDuct, straight_duct},
    geometry::*,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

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
    work: &Path,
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
    let folder = match &setup.mesh {
        FlowMesh::External(mesh) if mesh.has_polyhedra() => "cell_fields".to_owned(),
        _ => setup.numerics.iterations.to_string(),
    };
    let cells = match &setup.mesh {
        FlowMesh::External(mesh) => mesh.cell_count(),
        FlowMesh::Wedge {
            axial_cells,
            radial_cells,
            ..
        } => *axial_cells as usize * *radial_cells as usize,
    };
    let Some(pressure) = std::fs::read_to_string(work.join(folder).join("p"))
        .ok()
        .and_then(|field| crate::openfoam::internal_field::<f64>(&field))
        .filter(|field| field.len() == cells && field.iter().all(|v| v.is_finite()))
    else {
        return missing("the original pressure field is unavailable");
    };
    let readings = match &setup.mesh {
        FlowMesh::External(mesh) => samples(mesh, &pressure, &duct),
        FlowMesh::Wedge { axial_cells, .. } => {
            let stride = *axial_cells as usize;
            let dx = duct.length / f64::from(*axial_cells);
            pressure
                .iter()
                .enumerate()
                .map(|(cell, &pressure)| Sample {
                    along: ((cell % stride) as f64 + 0.5) * dx,
                    extent: dx,
                    volume: (2 * (cell / stride) + 1) as f64,
                    pressure,
                })
                .collect()
        }
    };
    let Some(pressure) = mean_pressure(&readings, &duct, distance) else {
        return missing("the cells near that section do not resolve the pressure along the duct");
    };
    let outlet = outlet_pressure(setup, evidence)?;
    Some(InteriorPressureDrop::Measured {
        pressure_drop_pa: pressure * setup.density_kg_m3
            - (outlet - setup.pressure_origin() * setup.density_kg_m3),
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

fn mean_pressure(samples: &[Sample], duct: &StraightDuct, distance: f64) -> Option<f64> {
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

fn samples(mesh: &crate::polymesh::PolyMesh, pressure: &[f64], duct: &StraightDuct) -> Vec<Sample> {
    let mut result: Vec<_> = mesh
        .cell_geometry()
        .zip(pressure)
        .map(|((centre, volume), &pressure)| Sample {
            along: dot(subtract(centre, duct.start), duct.axis),
            extent: 0.,
            volume,
            pressure,
        })
        .collect();
    for face in 0..mesh.face_count() {
        let (owner, neighbour) = mesh.face_cells(face);
        for &node in mesh.face_corners(face) {
            let coordinate = dot(subtract(mesh.points()[node], duct.start), duct.axis);
            for index in [Some(owner), neighbour].into_iter().flatten() {
                let cell = &mut result[index];
                cell.extent = cell.extent.max(2. * (coordinate - cell.along).abs());
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CaseDocument, Patch, PreparedCase, Template,
        flow_accuracy::tests::{export, swept_pipe},
        prepared::Setup,
        test_meshes,
    };
    use serde_json::Value;
    use std::path::PathBuf;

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

    fn drop_inside(mesh: &Path, profile: &str) -> Option<InteriorPressureDrop> {
        drop_with_gauge(mesh, profile, 0.)
    }

    fn drop_with_gauge(mesh: &Path, profile: &str, gauge: f64) -> Option<InteriorPressureDrop> {
        let setup = flow(mesh, profile);
        let evidence = Evidence::Pipe {
            patches: vec![Patch {
                name: "outlet".into(),
                faces: 1,
                area_m2: 1.,
                outward_flow_m3_s: None,
                mean_pressure_pa: Some(gauge * setup.density_kg_m3),
            }],
            pressure_drop_pa: 1.,
            outputs: Default::default(),
        };
        let FlowMesh::External(grid) = &setup.mesh else {
            unreachable!()
        };
        let work = tempfile::tempdir().unwrap();
        let folder = work.path().join(if grid.has_polyhedra() {
            "cell_fields".to_owned()
        } else {
            setup.numerics.iterations.to_string()
        });
        std::fs::create_dir(&folder).unwrap();
        let values = grid
            .cell_centres()
            .iter()
            .map(|point| format!("{:.15e}", gauge + GRADIENT * (LENGTH - point[0])))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(
            folder.join("p"),
            format!(
                "internalField nonuniform List<scalar> {} ( {values} );",
                grid.cell_count()
            ),
        )
        .unwrap();
        behind_uniform_inlet(&setup, work.path(), &evidence)
    }

    #[test]
    fn starting_the_pipe_at_the_outlet_gauge_avoids_a_false_initial_pressure_jump() {
        let root = tempfile::tempdir().unwrap();
        let mesh = export(&swept_pipe(6, 7), root.path());
        let mut setup = flow(&mesh, "uniform");
        let outlet = setup
            .patches
            .iter_mut()
            .find(|patch| matches!(patch.role, PatchRole::Outlet { .. }))
            .unwrap();
        outlet.role = PatchRole::Outlet {
            kinematic_pressure: 1000.,
        };
        let work = tempfile::tempdir().unwrap();
        crate::openfoam::write(&setup, work.path()).unwrap();
        let field = std::fs::read_to_string(work.path().join("0/p")).unwrap();
        let initial = field
            .split_once("internalField uniform ")
            .unwrap()
            .1
            .split(';')
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert_eq!(initial, 0.);
        assert!(
            field.contains("type fixedValue; value uniform 0e0;"),
            "{field}"
        );
        assert_eq!(setup.pressure_origin(), 1000.);
    }

    #[test]
    fn the_version_one_wedge_measures_the_drop_in_double_precision() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase06/pipe.json");
        let setup = FlowSetup::structured(&crate::Case::read(&path).unwrap()).unwrap();
        let work = tempfile::tempdir().unwrap();
        let folder = work.path().join(setup.numerics.iterations.to_string());
        std::fs::create_dir(&folder).unwrap();
        let values = (0..24)
            .flat_map(|_| {
                (0..100)
                    .map(|i| (100000. + (0.5 - (f64::from(i) + 0.5) * 0.005) * 0.001).to_string())
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(
            folder.join("p"),
            format!("internalField nonuniform List<scalar> 2400 ( {values} );"),
        )
        .unwrap();
        let evidence = Evidence::Pipe {
            patches: vec![Patch {
                name: setup.outlet().name.clone(),
                faces: 24,
                area_m2: 1.,
                outward_flow_m3_s: None,
                mean_pressure_pa: Some(100000. * setup.density_kg_m3),
            }],
            pressure_drop_pa: 0.5,
            outputs: Default::default(),
        };
        let result = behind_uniform_inlet(&setup, work.path(), &evidence);
        let Some(InteriorPressureDrop::Measured {
            pressure_drop_pa,
            distance_from_inlet_m,
            ..
        }) = result
        else {
            panic!("{result:?}")
        };
        assert_eq!(distance_from_inlet_m, 0.02);
        assert!((pressure_drop_pa - 0.48).abs() < 1e-6, "{pressure_drop_pa}");
    }

    #[test]
    fn a_change_of_pressure_origin_preserves_the_interior_drop() {
        let root = tempfile::tempdir().unwrap();
        let mesh = export(&swept_pipe(6, 7), root.path());
        let measured = |origin| {
            let Some(InteriorPressureDrop::Measured {
                pressure_drop_pa, ..
            }) = drop_with_gauge(&mesh, "uniform", origin)
            else {
                panic!()
            };
            pressure_drop_pa
        };
        let baseline = measured(0.);
        let shifted = measured(100_000.);
        assert!(
            (baseline - shifted).abs() < 0.001 * baseline.abs(),
            "{baseline} {shifted}"
        );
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
