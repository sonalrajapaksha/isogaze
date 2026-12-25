use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    Docker, FaceId, GEOMETRY_GRANT, GeometryDocument, GeometryJob, GeometryLimits, Surface,
    WallTime,
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

const WORKERS: usize = 2;
const RELATIVE_AREA: f64 = 1e-6;
const PLACE_M: f64 = 1e-7;

type Failure = Box<dyn Error + Send + Sync>;

#[derive(Deserialize)]
struct Sign {
    area_m2: f64,
    centre_m: [f64; 3],
    is_flat: bool,
}

#[derive(Deserialize)]
struct Plan {
    change: String,
    details: serde_json::Value,
    regions: BTreeMap<String, Vec<Sign>>,
    truth: BTreeMap<String, Vec<Sign>>,
}

fn named(document: &GeometryDocument, signs: &[Sign]) -> Result<Vec<FaceId>, Failure> {
    let mut faces = signs
        .iter()
        .map(|sign| {
            let fitting: Vec<_> = document
                .faces
                .iter()
                .filter(|face| {
                    let away: f64 = (0..3)
                        .map(|axis| (face.centre_m[axis] - sign.centre_m[axis]).powi(2))
                        .sum::<f64>()
                        .sqrt();
                    away <= PLACE_M
                        && (face.area_m2 - sign.area_m2).abs() <= RELATIVE_AREA * sign.area_m2
                        && matches!(face.surface, Surface::Plane {}) == sign.is_flat
                })
                .collect();
            match fitting[..] {
                [face] => Ok(face.id.clone()),
                _ => Err(format!("{} faces fit {:?}", fitting.len(), sign.centre_m)),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    faces.sort();
    Ok(faces)
}

fn describe(docker: &Docker, folder: &Path) -> Result<(), Failure> {
    let plan: Plan = serde_json::from_slice(&fs::read(folder.join("plan.json"))?)?;
    let read = |name: &str| -> Result<GeometryDocument, Failure> {
        let job = GeometryJob::read(
            &folder.join(format!("{name}.step")),
            GeometryLimits::default(),
        )?;
        let result = docker.geometry(
            &job,
            folder,
            GEOMETRY_GRANT.limits(WallTime::DEFAULT),
            &CancellationToken::default(),
        )?;
        Ok(result.document)
    };
    let (before, after) = (read("before")?, read("after")?);
    let name = |document: &GeometryDocument, signs: &BTreeMap<String, Vec<Sign>>| {
        signs
            .iter()
            .map(|(region, signs)| {
                named(document, signs)
                    .map(|faces| (region.clone(), faces))
                    .map_err(|error| format!("{region}: {error}").into())
            })
            .collect::<Result<BTreeMap<_, _>, Failure>>()
    };
    let change = json!({
        "change": plan.change,
        "details": plan.details,
        "regions": name(&before, &plan.regions)?,
        "truth": name(&after, &plan.truth)?,
    });
    fs::write(folder.join("before.json"), json!(before).to_string())?;
    fs::write(folder.join("after.json"), json!(after).to_string())?;
    fs::write(folder.join("change.json"), change.to_string())?;
    Ok(())
}

fn main() -> Result<(), Failure> {
    let root = env::args()
        .nth(1)
        .ok_or("usage: region_truth <folder of planned changes>")?;
    let mut waiting: Vec<PathBuf> = fs::read_dir(root)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    waiting.retain(|folder| {
        folder.join("plan.json").is_file() && !folder.join("change.json").is_file()
    });
    waiting.sort();
    let docker = Docker::local()?;
    let waiting = Mutex::new(waiting);
    let failed = Mutex::new(0);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                loop {
                    let Some(folder) = waiting.lock().expect("no panic").pop() else {
                        return;
                    };
                    if let Err(error) = describe(&docker, &folder) {
                        println!("{}: {error}", folder.display());
                        *failed.lock().expect("no panic") += 1;
                    }
                }
            });
        }
    });
    match failed.into_inner()? {
        0 => Ok(()),
        count => Err(format!("{count} changes have no truth").into()),
    }
}
