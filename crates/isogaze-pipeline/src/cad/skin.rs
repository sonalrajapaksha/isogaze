use super::{EdgeJoin, FaceId, GeometryDocument, GeometryView};
use crate::{
    DISK_BYTES, Docker, GMSH_IMAGE, GMSH_VERSION, SolveError, SolveLimits,
    docker::{ContainerJob, MESH_STAGING_PREFIX, Staging, native_platform},
    gmsh::{INVALID_REQUEST_EXIT, REPORTED_GMSH_VERSION, REPORTED_OCC_VERSION, read_bounded},
};
use isogaze_core::{graph::CancellationToken, project::sha256_bytes};
use serde_json::json;
use std::{fs, path::Path, time::Instant};

const PROGRAM: &str = include_str!("../gmsh/skin.py");
const SCRIPT: &str = "exec python3 -I -B /input/skin.py";

impl Docker {
    #[allow(clippy::too_many_arguments)]
    pub fn even_skins(
        &self,
        document: &GeometryDocument,
        step: &[u8],
        skins: &[FaceId],
        size_m: f64,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
    ) -> Result<GeometryView, SolveError> {
        if sha256_bytes(step) != document.source.shape_sha256 {
            return Err(SolveError::InvalidMesh(
                "The STEP file and the geometry document do not belong together".into(),
            ));
        }
        if !size_m.is_finite() || size_m <= 0. || skins.is_empty() {
            return Err(SolveError::InvalidMesh(
                "An even surface mesh needs at least one face and a positive size".into(),
            ));
        }
        let faces = skins
            .iter()
            .map(|id| {
                let face = document.face(id).ok_or_else(|| {
                    SolveError::InvalidMesh(format!("{id} is not a face of the document"))
                })?;
                Ok(json!({"id": id, "measure": face.area_m2, "centre_m": face.centre_m}))
            })
            .collect::<Result<Vec<_>, SolveError>>()?;
        let edges: Vec<_> = document
            .edges
            .iter()
            .filter(|edge| {
                edge.join != EdgeJoin::Seam && edge.faces.iter().any(|face| skins.contains(face))
            })
            .map(|edge| json!({"id": edge.id, "measure": edge.length_m, "centre_m": edge.centre_m}))
            .collect();
        let tolerance = document
            .bodies
            .iter()
            .map(|body| body.tolerance_m)
            .fold(1e-6, f64::max);
        let started = Instant::now();
        self.discover_gmsh(cancellation)?;
        let staging = Staging::new(staging_root, MESH_STAGING_PREFIX)?;
        let input = staging.input();
        fs::write(input.join("skin.py"), PROGRAM)?;
        fs::write(input.join("geometry.step"), step)?;
        fs::write(
            input.join("job.json"),
            json!({
                "gmsh_version": REPORTED_GMSH_VERSION,
                "occ_version": REPORTED_OCC_VERSION,
                "source_sha256": document.source.sha256,
                "size_m": size_m,
                "tolerance_m": tolerance,
                "faces": faces,
                "edges": edges,
            })
            .to_string(),
        )?;
        let run = self.run_container(
            &ContainerJob {
                image: GMSH_IMAGE,
                version: GMSH_VERSION,
                platform: native_platform(),
                script: SCRIPT,
                staging: &staging,
                runtime: None,
                packages: None,
                started,
                limits,
            },
            cancellation,
            |_| None::<()>,
            |()| {},
        )?;
        match run.exit_code {
            0 => GeometryView::parse(&read_bounded(
                &staging.work().join("view.json"),
                DISK_BYTES,
            )?),
            INVALID_REQUEST_EXIT => Err(SolveError::InvalidMesh(
                run.log
                    .lines()
                    .find_map(|line| line.strip_prefix("*ERROR "))
                    .unwrap_or("gmsh refused the faces")
                    .into(),
            )),
            _ => Err(run.failure(limits)),
        }
    }
}
