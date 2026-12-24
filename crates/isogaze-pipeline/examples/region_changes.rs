use isogaze_pipeline::{
    FaceId, FaceOrigins, GeometryDocument, Region, RegionDocument, RegionOutcome,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(Deserialize)]
struct Change {
    regions: BTreeMap<String, Vec<FaceId>>,
    truth: BTreeMap<String, Option<Vec<FaceId>>>,
    #[serde(default)]
    origins_before: FaceOrigins,
    #[serde(default)]
    origins_after: FaceOrigins,
    #[serde(default)]
    change: String,
}

#[derive(Default)]
struct Count {
    right: usize,
    refused: usize,
    refused_but_present: usize,
    wrong: usize,
}

fn geometry(path: &Path) -> Result<GeometryDocument, Box<dyn Error>> {
    let mut document: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
    let source = &mut document["source"];
    if source.get("shape_sha256").is_none() {
        source["shape_sha256"] = source["sha256"].clone();
    }
    Ok(GeometryDocument::parse(&serde_json::to_vec(&document)?)?)
}

fn judge(folder: &Path, with_origins: bool, count: &mut Count) -> Result<(), Box<dyn Error>> {
    let mut change: Change = serde_json::from_slice(&fs::read(folder.join("change.json"))?)?;
    if !with_origins {
        change.origins_before.clear();
        change.origins_after.clear();
    }
    let before = geometry(&folder.join("before.json"))?;
    let after = geometry(&folder.join("after.json"))?;
    let regions = change
        .regions
        .into_iter()
        .map(|(name, faces)| Region { name, faces })
        .collect();
    let report = RegionDocument::record(before, change.origins_before, regions)?
        .match_with(&after, &change.origins_after);
    for region in report.regions {
        let truth = change
            .truth
            .get(&region.name)
            .ok_or("a region has no truth")?;
        let present = truth.as_ref().filter(|faces| !faces.is_empty());
        let result = match &region.outcome {
            RegionOutcome::Kept { faces } | RegionOutcome::Split { faces } => {
                let found: BTreeSet<_> = faces.iter().collect();
                if present.is_some_and(|faces| faces.iter().collect::<BTreeSet<_>>() == found) {
                    count.right += 1;
                    continue;
                }
                count.wrong += 1;
                "WRONG"
            }
            RegionOutcome::Lost { .. } | RegionOutcome::Ambiguous { .. } => {
                count.refused += 1;
                if present.is_none() {
                    continue;
                }
                count.refused_but_present += 1;
                "refused"
            }
        };
        println!(
            "{result} {} {} ({}): {:?}, truth {truth:?}",
            folder.display(),
            region.name,
            change.change,
            region.outcome
        );
    }
    Ok(())
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let mut arguments: Vec<String> = env::args().skip(1).collect();
    let with_origins = !arguments.iter().any(|argument| argument == "--no-origins");
    arguments.retain(|argument| argument != "--no-origins");
    let [root] = arguments.as_slice() else {
        return Err("usage: region_changes <folder of changes> [--no-origins]".into());
    };
    let mut folders: Vec<PathBuf> = fs::read_dir(root)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    folders.retain(|folder| folder.join("change.json").is_file());
    folders.sort();
    let mut count = Count::default();
    for folder in &folders {
        judge(folder, with_origins, &mut count)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    println!(
        "{} changes: {} regions kept correctly, {} refused ({} of them still had a true match), {} wrong",
        folders.len(),
        count.right,
        count.refused,
        count.refused_but_present,
        count.wrong
    );
    Ok(if count.wrong == 0 && !folders.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
