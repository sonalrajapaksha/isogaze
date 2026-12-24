mod assembly;
mod matching;
mod motion;
#[cfg(test)]
mod tests;
mod views;

use crate::{
    DISK_BYTES, SolveError,
    cad::{Face, FaceId, GeometryDocument},
    gmsh::{FacePlace, read_bounded},
    mesh::require_region_names,
};
pub use assembly::*;
use matching::{FaceMatch, Matcher, same_origin};
use motion::{Motion, whole_motions};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
};
pub use views::*;

pub const REGION_DOCUMENT_VERSION: u32 = 1;
const REASON_CHARACTERS: usize = 4000;
const SHOWN_FACES: usize = 8;

pub type FaceOrigins = BTreeMap<FaceId, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegionInputs {
    pub record: PathBuf,
    pub geometry: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origins: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegionDocument {
    pub version: u32,
    pub geometry: GeometryDocument,
    #[serde(default)]
    pub origins: FaceOrigins,
    pub regions: Vec<Region>,
    #[serde(default)]
    pub assignments: Vec<Assignment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub name: String,
    pub faces: Vec<FaceId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub region: String,
    pub faces: Vec<FaceId>,
    pub geometry_sha256: String,
    pub engineer: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum RegionOutcome {
    Kept {
        faces: Vec<FaceId>,
    },
    Split {
        faces: Vec<FaceId>,
    },
    Lost {
        reason: String,
    },
    Ambiguous {
        reason: String,
        candidates: Vec<FaceId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RegionMatch {
    pub name: String,
    #[serde(flatten)]
    pub outcome: RegionOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RegionReport {
    pub regions: Vec<RegionMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionRefusal {
    pub refused: Vec<RegionMatch>,
}

impl fmt::Display for RegionRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, region) in self.refused.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            match &region.outcome {
                RegionOutcome::Lost { reason } => {
                    write!(formatter, "{} is lost: {reason}", region.name)?;
                }
                RegionOutcome::Ambiguous { reason, candidates } => {
                    write!(formatter, "{} is ambiguous: {reason}", region.name)?;
                    if !candidates.is_empty() {
                        write!(formatter, " (possible: {})", shown(candidates))?;
                    }
                }
                RegionOutcome::Kept { .. } | RegionOutcome::Split { .. } => {}
            }
        }
        Ok(())
    }
}

fn shown(faces: &[FaceId]) -> String {
    let mut text = faces
        .iter()
        .take(SHOWN_FACES)
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if faces.len() > SHOWN_FACES {
        text.push_str(&format!(" and {} more", faces.len() - SHOWN_FACES));
    }
    text
}

impl RegionReport {
    pub fn accepted(self) -> Result<Vec<Region>, SolveError> {
        let refused: Vec<RegionMatch> = self
            .regions
            .iter()
            .filter(|region| {
                matches!(
                    region.outcome,
                    RegionOutcome::Lost { .. } | RegionOutcome::Ambiguous { .. }
                )
            })
            .cloned()
            .collect();
        if !refused.is_empty() {
            return Err(SolveError::Regions(RegionRefusal { refused }));
        }
        Ok(self
            .regions
            .into_iter()
            .filter_map(|region| match region.outcome {
                RegionOutcome::Kept { faces } | RegionOutcome::Split { faces } => Some(Region {
                    name: region.name,
                    faces,
                }),
                RegionOutcome::Lost { .. } | RegionOutcome::Ambiguous { .. } => None,
            })
            .collect())
    }
}

impl RegionDocument {
    pub fn record(
        geometry: GeometryDocument,
        origins: FaceOrigins,
        regions: Vec<Region>,
    ) -> Result<Self, SolveError> {
        let document = Self {
            version: REGION_DOCUMENT_VERSION,
            geometry,
            origins,
            regions,
            assignments: Vec::new(),
        };
        document.validate()?;
        Ok(document)
    }

    pub fn read(path: &Path) -> Result<Self, SolveError> {
        Self::parse(&read_bounded(path, DISK_BYTES)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, SolveError> {
        let document: Self = serde_json::from_slice(bytes)
            .map_err(|error| SolveError::InvalidCase(format!("region document: {error}")))?;
        document.validate()?;
        Ok(document)
    }

    fn validate(&self) -> Result<(), SolveError> {
        if self.version != REGION_DOCUMENT_VERSION {
            return Err(SolveError::Unsupported(format!(
                "region document version {}",
                self.version
            )));
        }
        self.geometry.validate()?;
        require_region_names(self.regions.iter().map(|region| region.name.as_str()))?;
        let mut owners = BTreeMap::new();
        for region in &self.regions {
            if region.faces.is_empty() {
                return Err(SolveError::InvalidCase(format!(
                    "region {} has no face",
                    region.name
                )));
            }
            for face in &region.faces {
                self.geometry.face(face).ok_or_else(|| {
                    SolveError::InvalidCase(format!(
                        "region {} uses face {face}, which its geometry does not have",
                        region.name
                    ))
                })?;
                if let Some(owner) = owners.insert(face, &region.name) {
                    return Err(SolveError::InvalidCase(format!(
                        "face {face} belongs to both {owner} and {}",
                        region.name
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn match_with(&self, geometry: &GeometryDocument, origins: &FaceOrigins) -> RegionReport {
        let index: BTreeMap<&FaceId, usize> = self
            .geometry
            .faces
            .iter()
            .enumerate()
            .map(|(index, face)| (&face.id, index))
            .collect();
        let allowed = || same_origin(&self.geometry, geometry, &self.origins, origins);
        let faces = Matcher::new(&self.geometry, geometry).run(allowed());
        let motions = whole_motions(&self.geometry, geometry, allowed());
        let is_turned = !motions.is_empty() && motions.iter().all(|motion| motion.is_turned);
        let mut claims: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (old, found) in faces.iter().enumerate() {
            match found {
                FaceMatch::Found(news) => {
                    for new in news {
                        claims.entry(*new).or_default().insert(old);
                    }
                }
                FaceMatch::Merged { into, .. } => {
                    claims.entry(*into).or_default().insert(old);
                }
                FaceMatch::Lost(_) | FaceMatch::Unclear { .. } => {}
            }
        }
        RegionReport {
            regions: self
                .regions
                .iter()
                .map(|region| {
                    let members: BTreeSet<usize> =
                        region.faces.iter().map(|face| index[face]).collect();
                    RegionMatch {
                        name: region.name.clone(),
                        outcome: self
                            .by_history(&members, &faces, geometry, origins)
                            .unwrap_or_else(|| {
                                let still = join(&members, &faces, &claims, &geometry.faces);
                                if is_turned {
                                    turned(&members, &motions, &faces, still, &geometry.faces)
                                } else {
                                    still
                                }
                            }),
                    }
                })
                .collect(),
        }
    }

    fn by_history(
        &self,
        members: &BTreeSet<usize>,
        found: &[FaceMatch],
        geometry: &GeometryDocument,
        origins: &FaceOrigins,
    ) -> Option<RegionOutcome> {
        if self.origins.is_empty() || origins.is_empty() {
            return None;
        }
        let texts: BTreeSet<&String> = members
            .iter()
            .map(|old| self.origins.get(&self.geometry.faces[*old].id))
            .collect::<Option<_>>()?;
        let whole = self
            .geometry
            .faces
            .iter()
            .enumerate()
            .filter(|(_, face)| {
                self.origins
                    .get(&face.id)
                    .is_some_and(|text| texts.contains(text))
            })
            .all(|(old, _)| members.contains(&old));
        if !whole {
            return None;
        }
        for text in &texts {
            if !geometry
                .faces
                .iter()
                .any(|face| origins.get(&face.id) == Some(*text))
            {
                return Some(RegionOutcome::Lost {
                    reason: format!("the new shape has no face from {text}"),
                });
            }
        }
        let faces: Vec<FaceId> = geometry
            .faces
            .iter()
            .filter(|face| {
                origins
                    .get(&face.id)
                    .is_some_and(|text| texts.contains(text))
            })
            .map(|face| face.id.clone())
            .collect();
        for text in texts {
            let made = |origins: &FaceOrigins, face: &Face| origins.get(&face.id) == Some(text);
            let mut left: BTreeSet<usize> = (0..geometry.faces.len())
                .filter(|new| made(origins, &geometry.faces[*new]))
                .collect();
            let mut unexplained = 0;
            for old in members
                .iter()
                .filter(|old| made(&self.origins, &self.geometry.faces[**old]))
            {
                match &found[*old] {
                    FaceMatch::Found(news) => left.retain(|new| !news.contains(new)),
                    FaceMatch::Merged { into, .. } => {
                        left.remove(into);
                    }
                    FaceMatch::Lost(_) | FaceMatch::Unclear { .. } => unexplained += 1,
                }
            }
            if left.len() < unexplained {
                return Some(RegionOutcome::Ambiguous {
                    reason: format!(
                        "{text} made fewer faces than before, so a face of the region may be gone"
                    ),
                    candidates: faces,
                });
            }
        }
        Some(if faces.len() > members.len() {
            RegionOutcome::Split { faces }
        } else {
            RegionOutcome::Kept { faces }
        })
    }

    pub fn assign(
        &self,
        geometry: GeometryDocument,
        origins: FaceOrigins,
        assigned: &BTreeMap<String, Vec<FaceId>>,
        engineer: &str,
        reason: &str,
    ) -> Result<Self, SolveError> {
        if assigned.is_empty() {
            return Err(SolveError::InvalidCase("name at least one region".into()));
        }
        let (known, new): (BTreeMap<_, _>, BTreeMap<_, _>) = assigned
            .iter()
            .map(|(name, faces)| (name.clone(), faces.clone()))
            .partition(|(name, _)| self.regions.iter().any(|region| region.name == *name));
        let mut document = self.reassign(geometry, origins, &known, engineer, reason)?;
        for (name, faces) in new {
            document.assignments.push(Assignment {
                region: name.clone(),
                faces: faces.clone(),
                geometry_sha256: document.geometry.source.shape_sha256.clone(),
                engineer: engineer.into(),
                reason: reason.into(),
            });
            document.regions.push(Region { name, faces });
        }
        document.validate()?;
        Ok(document)
    }

    pub fn reassign(
        &self,
        geometry: GeometryDocument,
        origins: FaceOrigins,
        assigned: &BTreeMap<String, Vec<FaceId>>,
        engineer: &str,
        reason: &str,
    ) -> Result<Self, SolveError> {
        if engineer.trim().is_empty()
            || reason.trim().is_empty()
            || engineer.chars().count() > REASON_CHARACTERS
            || reason.chars().count() > REASON_CHARACTERS
        {
            return Err(SolveError::InvalidCase(
                "a new assignment needs the name of the engineer and a reason".into(),
            ));
        }
        if let Some(unknown) = assigned
            .keys()
            .find(|name| !self.regions.iter().any(|region| region.name == **name))
        {
            return Err(SolveError::InvalidCase(format!(
                "there is no region {unknown} to assign"
            )));
        }
        let mut report = self.match_with(&geometry, &origins);
        for region in &mut report.regions {
            if let Some(faces) = assigned.get(&region.name) {
                region.outcome = RegionOutcome::Kept {
                    faces: faces.clone(),
                };
            }
        }
        let regions = report.accepted()?;
        let mut document = Self::record(geometry, origins, regions)?;
        document.assignments.clone_from(&self.assignments);
        document
            .assignments
            .extend(assigned.iter().map(|(region, faces)| Assignment {
                region: region.clone(),
                faces: faces.clone(),
                geometry_sha256: document.geometry.source.shape_sha256.clone(),
                engineer: engineer.into(),
                reason: reason.into(),
            }));
        Ok(document)
    }
}

fn turned(
    members: &BTreeSet<usize>,
    motions: &[Motion],
    faces: &[FaceMatch],
    still: RegionOutcome,
    new: &[Face],
) -> RegionOutcome {
    let ids = |faces: &BTreeSet<usize>| faces.iter().map(|face| new[*face].id.clone()).collect();
    let images: BTreeSet<BTreeSet<usize>> = motions
        .iter()
        .map(|motion| members.iter().map(|face| motion.to[*face]).collect())
        .collect();
    let candidates =
        |images: &BTreeSet<BTreeSet<usize>>| ids(&images.iter().flatten().copied().collect());
    let [image] = images.iter().collect::<Vec<_>>()[..] else {
        return RegionOutcome::Ambiguous {
            reason: "the whole shape was turned, and it fits itself in several ways".into(),
            candidates: candidates(&images),
        };
    };
    let moved: Vec<FaceId> = ids(image);
    let is_doubtful = faces.iter().enumerate().any(|(old, found)| {
        matches!(found, FaceMatch::Found(news)
            if motions.iter().all(|motion| news[..] != [motion.to[old]]))
    });
    match still {
        RegionOutcome::Kept { faces } if faces == moved => RegionOutcome::Kept { faces },
        RegionOutcome::Lost { .. } | RegionOutcome::Ambiguous { .. } if !is_doubtful => {
            RegionOutcome::Kept { faces: moved }
        }
        _ => RegionOutcome::Ambiguous {
            reason: "either the whole shape was turned, or some of its faces changed".into(),
            candidates: moved,
        },
    }
}

fn join(
    members: &BTreeSet<usize>,
    found: &[FaceMatch],
    claims: &BTreeMap<usize, BTreeSet<usize>>,
    new: &[Face],
) -> RegionOutcome {
    let ids = |faces: &[usize]| faces.iter().map(|face| new[*face].id.clone()).collect();
    let mut kept = BTreeSet::new();
    let mut is_split = false;
    let mut lost = None;
    for old in members {
        match &found[*old] {
            FaceMatch::Found(faces) => {
                is_split |= faces.len() > 1;
                kept.extend(faces.iter().copied());
            }
            FaceMatch::Merged { into, with } => {
                if !with.iter().all(|part| members.contains(part)) {
                    return RegionOutcome::Ambiguous {
                        reason: "a face was joined with a face outside the region".into(),
                        candidates: ids(&[*into]),
                    };
                }
                kept.insert(*into);
            }
            FaceMatch::Unclear { reason, options } => {
                return RegionOutcome::Ambiguous {
                    reason: reason.clone(),
                    candidates: ids(options),
                };
            }
            FaceMatch::Lost(reason) => lost = Some(reason.clone()),
        }
    }
    if let Some(reason) = lost {
        return RegionOutcome::Lost { reason };
    }
    if let Some(shared) = kept
        .iter()
        .find(|face| !claims[face].iter().all(|old| members.contains(old)))
    {
        return RegionOutcome::Ambiguous {
            reason: "a face of the new shape fits faces of two regions".into(),
            candidates: ids(&[*shared]),
        };
    }
    let faces = ids(&kept.into_iter().collect::<Vec<_>>());
    if is_split {
        RegionOutcome::Split { faces }
    } else {
        RegionOutcome::Kept { faces }
    }
}

pub(crate) struct ResolvedRegions {
    pub faces: BTreeMap<String, Vec<FacePlace>>,
}

impl RegionInputs {
    pub(crate) fn resolve(
        &self,
        directory: &Path,
        cad_sha256: &str,
    ) -> Result<ResolvedRegions, SolveError> {
        let path = |path: &Path| crate::pipeline::resolve(path, directory);
        let record = RegionDocument::read(&path(&self.record)?)?;
        let geometry = GeometryDocument::read(&path(&self.geometry)?)?;
        if geometry.source.shape_sha256 != cad_sha256 {
            return Err(SolveError::InvalidCase(
                "the geometry document describes another version of the CAD file, so read the file again".into(),
            ));
        }
        let origins = match &self.origins {
            Some(origins) => read_origins(&path(origins)?)?,
            None => FaceOrigins::new(),
        };
        let regions = record.match_with(&geometry, &origins).accepted()?;
        Ok(ResolvedRegions {
            faces: regions
                .into_iter()
                .map(|region| {
                    let places = region
                        .faces
                        .iter()
                        .filter_map(|id| geometry.face(id))
                        .map(|face| FacePlace {
                            area_m2: face.area_m2,
                            centre_m: face.centre_m,
                        })
                        .collect();
                    (region.name, places)
                })
                .collect(),
        })
    }
}

pub fn read_origins(path: &Path) -> Result<FaceOrigins, SolveError> {
    serde_json::from_slice(&read_bounded(path, DISK_BYTES)?)
        .map_err(|error| SolveError::InvalidCase(format!("face origins: {error}")))
}
