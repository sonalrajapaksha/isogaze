use crate::{
    CaseError, MeshRegion, RegionKind, RegionName,
    geometry::*,
    mesh_budget::{MeshBudget, invalid},
};
use isogaze_core::project::sha256_bytes;
use std::{collections::BTreeMap, fmt::Write, fs, ops::Range, path::Path, str::FromStr};

mod annulus;
mod decompose;
mod dual;

pub(crate) const FILES: [&str; 6] = [
    "points",
    "faces",
    "owner",
    "neighbour",
    "boundary",
    "cellZones",
];

#[derive(Debug, Clone)]
pub(crate) struct MeshPatch {
    pub(crate) name: RegionName,
    pub(crate) faces: Range<usize>,
}

#[derive(Debug, Clone)]
struct CellZone {
    name: RegionName,
    cells: Vec<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct PolyMesh {
    points: Vec<Vector>,
    faces: Vec<Vec<usize>>,
    owner: Vec<usize>,
    neighbour: Vec<usize>,
    pub(crate) patches: Vec<MeshPatch>,
    zones: Vec<CellZone>,
    pub(crate) sha256: String,
}

impl PolyMesh {
    pub(crate) fn one_layer_depth(
        &self,
        eligible_end: impl Fn(&MeshPatch) -> bool,
        eligible_axis: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let ends = self
            .patches
            .iter()
            .filter(|patch| eligible_end(patch))
            .collect::<Vec<_>>();
        let [front, back] = ends.as_slice() else {
            return None;
        };
        if ends
            .iter()
            .any(|patch| patch.faces.len() != self.cell_count())
        {
            return None;
        }
        (0..3).find(|&axis| {
            if !eligible_axis(axis) {
                return false;
            }
            let (min, max) = self
                .points()
                .iter()
                .map(|point| point[axis])
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), point| {
                    (min.min(point), max.max(point))
                });
            let tolerance = (max - min) * 1e-10;
            let on_plane = |point: Vector, plane: f64| (point[axis] - plane).abs() <= tolerance;
            if min >= max
                || !self
                    .points()
                    .iter()
                    .all(|&point| on_plane(point, min) || on_plane(point, max))
            {
                return false;
            }
            let covers = |patch: &MeshPatch, plane| {
                let mut cells = vec![false; self.cell_count()];
                patch.faces.clone().all(|face| {
                    let (cell, _) = self.face_cells(face);
                    !std::mem::replace(&mut cells[cell], true)
                        && self
                            .face_corners(face)
                            .iter()
                            .all(|&node| on_plane(self.points()[node], plane))
                })
            };
            (covers(front, min) && covers(back, max)) || (covers(front, max) && covers(back, min))
        })
    }

    pub(crate) fn read(directory: &Path, budget: &mut MeshBudget) -> Result<Self, CaseError> {
        let mut texts = Vec::new();
        for file in FILES {
            texts.push(budget.read_text(&directory.join(file), file)?);
        }
        let digests: String = texts
            .iter()
            .map(|text| sha256_bytes(text.as_bytes()))
            .collect();
        let points =
            Parser::open("points", &texts[0], &["vectorField"], budget)?.whole(|parser| {
                parser.list(|parser| {
                    parser.expect("(")?;
                    let point = [parser.number()?, parser.number()?, parser.number()?];
                    parser.expect(")")?;
                    if point.iter().all(|value: &f64| value.is_finite()) {
                        Ok(point)
                    } else {
                        Err(parser.error("point coordinates must be finite"))
                    }
                })
            })?;
        let faces = Parser::open("faces", &texts[1], &["faceList"], budget)?
            .whole(|parser| parser.list(|parser| parser.list(Parser::number::<usize>)))?;
        let owner =
            Parser::open("owner", &texts[2], &["labelList"], budget)?.whole(Parser::labels)?;
        let neighbour =
            Parser::open("neighbour", &texts[3], &["labelList"], budget)?.whole(Parser::labels)?;
        let patches = Parser::open("boundary", &texts[4], &["polyBoundaryMesh"], budget)?.whole(
            |parser| {
                parser.list(|parser| {
                    let name = RegionName::new("boundary", parser.next()?)?;
                    let (mut count, mut start) = (None, None);
                    parser.dictionary(false, |parser, key| {
                        match key {
                            "nFaces" => count = Some(parser.number::<usize>()?),
                            "startFace" => start = Some(parser.number::<usize>()?),
                            _ => {}
                        }
                        Ok(())
                    })?;
                    let faces = start
                        .zip(count)
                        .and_then(|(start, count)| Some(start..start.checked_add(count)?))
                        .ok_or_else(|| parser.error("a patch needs nFaces and startFace"))?;
                    Ok(MeshPatch { name, faces })
                })
            },
        )?;
        let zones = Parser::open(
            "cellZones",
            &texts[5],
            &["regIOobject", "cellZoneMesh"],
            budget,
        )?
        .whole(|parser| {
            parser.list(|parser| {
                let name = RegionName::new("cellZones", parser.next()?)?;
                let mut cells = None;
                parser.dictionary(false, |parser, key| {
                    if key == "cellLabels" {
                        if parser.peek() == Some("List<label>") {
                            parser.next()?;
                        }
                        cells = Some(parser.labels()?);
                    }
                    Ok(())
                })?;
                let cells = cells.ok_or_else(|| parser.error("a zone needs cellLabels"))?;
                Ok(CellZone { name, cells })
            })
        })?;
        let mesh = Self {
            points,
            faces,
            owner,
            neighbour,
            patches,
            zones,
            sha256: sha256_bytes(digests.as_bytes()),
        };
        mesh.validate(budget)?;
        Ok(mesh)
    }

    fn validate(&self, budget: &MeshBudget) -> Result<(), CaseError> {
        let mut last_face = vec![None; self.points.len()];
        for (index, face) in self.faces.iter().enumerate() {
            budget.require_active()?;
            let distinct = face.iter().all(|&point| {
                last_face
                    .get_mut(point)
                    .is_some_and(|last| last.replace(index) != Some(index))
            });
            if face.len() < 3 || !distinct {
                return Err(invalid(
                    "faces",
                    format!("face {index} needs three or more distinct existing points"),
                ));
            }
        }
        if self.owner.len() != self.faces.len() || self.neighbour.len() > self.owner.len() {
            return Err(invalid(
                "owner",
                "owner and neighbour lengths do not match the faces",
            ));
        }
        if let Some(face) =
            (0..self.neighbour.len()).find(|&face| self.owner[face] >= self.neighbour[face])
        {
            return Err(invalid(
                "neighbour",
                format!("face {face} must have an owner below its neighbour"),
            ));
        }
        let cells = self.cell_count();
        if cells == 0 || cells > self.faces.len() {
            return Err(invalid("owner", "cell labels do not match the faces"));
        }
        let mut next = self.neighbour.len();
        for patch in &self.patches {
            if patch.faces.start != next || patch.faces.end > self.faces.len() {
                return Err(invalid(
                    "boundary",
                    format!("patch {} does not continue the face list", patch.name),
                ));
            }
            if patch.faces.is_empty() {
                return Err(invalid(
                    "boundary",
                    format!("patch {} has no faces", patch.name),
                ));
            }
            next = patch.faces.end;
        }
        if next != self.faces.len() {
            return Err(invalid(
                "boundary",
                "patches do not cover every boundary face",
            ));
        }
        let mut zoned = vec![false; cells];
        for zone in &self.zones {
            budget.require_active()?;
            if zone.cells.is_empty() {
                return Err(invalid(
                    "cellZones",
                    format!("zone {} has no cells", zone.name),
                ));
            }
            for &cell in &zone.cells {
                match zoned.get_mut(cell) {
                    Some(assigned) if !*assigned => *assigned = true,
                    _ => {
                        return Err(invalid(
                            "cellZones",
                            format!(
                                "cell {cell} in zone {} is missing or in two zones",
                                zone.name
                            ),
                        ));
                    }
                }
            }
        }
        if let Some(cell) = zoned.iter().position(|assigned| !assigned) {
            return Err(invalid("cellZones", format!("cell {cell} is in no zone")));
        }
        Ok(())
    }

    pub(crate) fn from_cells(
        points: Vec<Vector>,
        faces: Vec<Vec<usize>>,
        owner: Vec<usize>,
        neighbour: Vec<usize>,
    ) -> Result<Self, String> {
        if owner.len() != faces.len() || neighbour.len() > faces.len() {
            return Err("the cell lists do not match the faces".into());
        }
        if faces.iter().any(|face| face.len() < 3) {
            return Err("a face has fewer than 3 points".into());
        }
        if faces.iter().flatten().any(|&point| point >= points.len()) {
            return Err("a face uses a point that does not exist".into());
        }
        let mesh = Self {
            points,
            faces,
            owner,
            neighbour,
            patches: Vec::new(),
            zones: Vec::new(),
            sha256: String::new(),
        };
        if mesh.cell_count() > mesh.faces.len() {
            return Err("there are more cells than faces".into());
        }
        Ok(mesh)
    }

    pub(crate) fn points(&self) -> &[Vector] {
        &self.points
    }

    pub(crate) fn faces(&self) -> &[Vec<usize>] {
        &self.faces
    }

    pub(crate) fn owner(&self) -> &[usize] {
        &self.owner
    }

    pub(crate) fn neighbour(&self) -> &[usize] {
        &self.neighbour
    }

    pub(crate) fn cell_count(&self) -> usize {
        self.owner
            .iter()
            .chain(&self.neighbour)
            .max()
            .map_or(0, |cell| cell.saturating_add(1))
    }

    pub(crate) fn regions(&self) -> Vec<MeshRegion> {
        let region = |name: &RegionName, kind| MeshRegion {
            name: name.clone(),
            kind,
        };
        self.patches
            .iter()
            .map(|patch| region(&patch.name, RegionKind::Boundary))
            .chain(
                self.zones
                    .iter()
                    .map(|zone| region(&zone.name, RegionKind::Volume)),
            )
            .collect()
    }

    pub(crate) fn patch(&self, name: &RegionName) -> Option<&MeshPatch> {
        self.patches.iter().find(|patch| patch.name == *name)
    }

    pub(crate) fn face_count(&self) -> usize {
        self.faces.len()
    }

    pub(crate) fn face_cells(&self, face: usize) -> (usize, Option<usize>) {
        (self.owner[face], self.neighbour.get(face).copied())
    }

    pub(crate) fn rim_edges(&self, patch: &MeshPatch) -> Vec<f64> {
        self.rim(patch)
            .into_iter()
            .map(|[a, b]| norm(subtract(a, b)))
            .collect()
    }

    pub(crate) fn rim(&self, patch: &MeshPatch) -> Vec<[Vector; 2]> {
        let mut uses = BTreeMap::<[usize; 2], usize>::new();
        for face in patch.faces.clone() {
            let corners = &self.faces[face];
            for (index, &first) in corners.iter().enumerate() {
                let second = corners[(index + 1) % corners.len()];
                *uses
                    .entry([first.min(second), first.max(second)])
                    .or_default() += 1;
            }
        }
        uses.into_iter()
            .filter(|(_, count)| *count == 1)
            .map(|(edge, _)| edge.map(|point| self.points[point]))
            .collect()
    }

    pub(crate) fn face_corners(&self, face: usize) -> &[usize] {
        &self.faces[face]
    }

    pub(crate) fn face_points(&self, face: usize) -> Vec<Vector> {
        self.faces[face]
            .iter()
            .map(|&point| self.points[point])
            .collect()
    }

    pub(crate) fn write<'a>(
        &self,
        directory: &Path,
        patch_type: impl Fn(&RegionName) -> &'a str,
    ) -> std::io::Result<()> {
        fs::create_dir(directory)?;
        let save = |file: &str, class: &str, count: usize, body: &str| {
            fs::write(
                directory.join(file),
                format!(
                    "FoamFile {{ version 2.0; format ascii; class {class}; location \"constant/polyMesh\"; object {file}; }}\n{count}\n(\n{body})\n"
                ),
            )
        };
        let labels = |labels: &[usize]| {
            labels.iter().fold(String::new(), |mut text, label| {
                writeln!(text, "{label}").unwrap();
                text
            })
        };
        let mut body = String::new();
        for [x, y, z] in &self.points {
            writeln!(body, "({x:e} {y:e} {z:e})").unwrap();
        }
        save("points", "vectorField", self.points.len(), &body)?;
        body.clear();
        for face in &self.faces {
            write!(body, "{}(", face.len()).unwrap();
            for (index, point) in face.iter().enumerate() {
                let separator = if index == 0 { "" } else { " " };
                write!(body, "{separator}{point}").unwrap();
            }
            body.push_str(")\n");
        }
        save("faces", "faceList", self.faces.len(), &body)?;
        save("owner", "labelList", self.owner.len(), &labels(&self.owner))?;
        save(
            "neighbour",
            "labelList",
            self.neighbour.len(),
            &labels(&self.neighbour),
        )?;
        body.clear();
        for patch in &self.patches {
            writeln!(
                body,
                "{} {{ type {}; nFaces {}; startFace {}; }}",
                patch.name,
                patch_type(&patch.name),
                patch.faces.len(),
                patch.faces.start
            )
            .unwrap();
        }
        save("boundary", "polyBoundaryMesh", self.patches.len(), &body)?;
        body.clear();
        for zone in &self.zones {
            writeln!(
                body,
                "{} {{ type cellZone; cellLabels List<label> {}\n(\n{}); }}",
                zone.name,
                zone.cells.len(),
                labels(&zone.cells)
            )
            .unwrap();
        }
        save("cellZones", "regIOobject", self.zones.len(), &body)
    }
}

struct Parser<'a, 'b> {
    file: &'static str,
    rest: &'a str,
    budget: &'a mut MeshBudget<'b>,
}

impl<'a, 'b> Parser<'a, 'b> {
    fn open(
        file: &'static str,
        text: &'a str,
        classes: &[&str],
        budget: &'a mut MeshBudget<'b>,
    ) -> Result<Self, CaseError> {
        let mut parser = Self {
            file,
            rest: text,
            budget,
        };
        parser.skip_blank()?;
        parser.expect("FoamFile")?;
        let (mut ascii, mut class) = (false, false);
        parser.dictionary(file == "cellZones", |parser, key| {
            match key {
                "format" => ascii = parser.peek() == Some("ascii"),
                "class" => class = parser.peek().is_some_and(|found| classes.contains(&found)),
                _ => {}
            }
            Ok(())
        })?;
        if ascii && class {
            Ok(parser)
        } else {
            Err(parser.error(&format!(
                "expected an ascii file of class {}",
                classes.join(" or ")
            )))
        }
    }

    fn whole<T>(
        mut self,
        read: impl FnOnce(&mut Self) -> Result<T, CaseError>,
    ) -> Result<T, CaseError> {
        let value = read(&mut self)?;
        if self.rest.is_empty() {
            Ok(value)
        } else {
            Err(self.error("unexpected text after the list"))
        }
    }

    fn error(&self, detail: &str) -> CaseError {
        invalid(self.file, detail)
    }

    fn skip_blank(&mut self) -> Result<(), CaseError> {
        loop {
            self.rest = self.rest.trim_start();
            if let Some(comment) = self.rest.strip_prefix("//") {
                self.rest = comment.split_once('\n').map_or("", |(_, rest)| rest);
            } else if let Some(comment) = self.rest.strip_prefix("/*") {
                self.rest = comment
                    .split_once("*/")
                    .ok_or_else(|| self.error("unterminated comment"))?
                    .1;
            } else {
                return Ok(());
            }
        }
    }

    fn token(&self) -> Result<&'a str, CaseError> {
        let first = self
            .rest
            .chars()
            .next()
            .ok_or_else(|| self.error("unexpected end of file"))?;
        let length = match first {
            '(' | ')' | '{' | '}' | ';' => 1,
            '"' => {
                self.rest[1..]
                    .find(['"', '\n'])
                    .filter(|&end| self.rest.as_bytes()[end + 1] == b'"')
                    .ok_or_else(|| self.error("unterminated string"))?
                    + 2
            }
            _ => self
                .rest
                .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '{' | '}' | ';' | '"'))
                .unwrap_or(self.rest.len()),
        };
        let token = &self.rest[..length];
        if !token.starts_with('"') && token.contains(['#', '$']) {
            return Err(self.error("directives and substitutions are not accepted"));
        }
        Ok(token)
    }

    fn peek(&self) -> Option<&'a str> {
        self.token().ok()
    }

    fn next(&mut self) -> Result<&'a str, CaseError> {
        let token = self.token()?;
        self.rest = &self.rest[token.len()..];
        self.skip_blank()?;
        Ok(token)
    }

    fn expect(&mut self, expected: &str) -> Result<(), CaseError> {
        let found = self.next()?;
        if found == expected {
            Ok(())
        } else {
            Err(self.error(&format!("expected {expected:?}, found {found:?}")))
        }
    }

    fn number<T: FromStr>(&mut self) -> Result<T, CaseError> {
        let token = self.next()?;
        token
            .parse()
            .map_err(|_| self.error(&format!("expected a number, found {token:?}")))
    }

    fn count(&mut self) -> Result<usize, CaseError> {
        let count: usize = self.number()?;
        self.budget
            .charge(count as u64)
            .map_err(|detail| self.error(&detail))?;
        Ok(count)
    }

    fn labels(&mut self) -> Result<Vec<usize>, CaseError> {
        let count = self.count()?;
        if self.peek() != Some("{") {
            return self.items(count, Self::number);
        }
        self.next()?;
        let label = self.number()?;
        self.expect("}")?;
        Ok(vec![label; count])
    }

    fn list<T>(
        &mut self,
        item: impl FnMut(&mut Self) -> Result<T, CaseError>,
    ) -> Result<Vec<T>, CaseError> {
        let count = self.count()?;
        if self.peek() == Some("{") {
            return Err(self.error("repeated entries in braces are accepted only in label lists"));
        }
        self.items(count, item)
    }

    fn items<T>(
        &mut self,
        count: usize,
        mut item: impl FnMut(&mut Self) -> Result<T, CaseError>,
    ) -> Result<Vec<T>, CaseError> {
        self.expect("(")?;
        let mut items = Vec::new();
        while self.peek().is_some_and(|token| token != ")") {
            self.budget.require_active()?;
            if items.len() == count {
                return Err(self.error(&format!("list holds more than its {count} entries")));
            }
            items.push(item(self)?);
        }
        self.expect(")")?;
        if items.len() == count {
            Ok(items)
        } else {
            Err(self.error(&format!(
                "list declares {count} entries and holds {}",
                items.len()
            )))
        }
    }

    fn dictionary(
        &mut self,
        read_zone_metadata: bool,
        mut entry: impl FnMut(&mut Self, &str) -> Result<(), CaseError>,
    ) -> Result<(), CaseError> {
        self.expect("{")?;
        loop {
            let key = self.next()?;
            if key == "}" {
                return Ok(());
            }
            if read_zone_metadata && key == "meta" {
                self.expect("{")?;
                self.expect("names")?;
                self.list(|parser| RegionName::new("cell zone metadata", parser.next()?))?;
                self.expect(";")?;
                self.expect("}")?;
                continue;
            }
            entry(self, key)?;
            loop {
                match self.next()? {
                    ";" => break,
                    "{" | "}" => return Err(self.error(&format!("malformed entry {key:?}"))),
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_meshes;
    use isogaze_core::graph::CancellationToken;

    #[test]
    fn cancellation_stops_every_step_of_reading() {
        let root = tempfile::tempdir().unwrap();
        let exported = test_meshes::write_poly_mesh(
            &test_meshes::pipe(0.005, 0.03, 1, 2),
            root.path(),
            ["inlet", "outlet", "wall"],
            "fluid",
            test_meshes::end_or_side(0.03),
        );
        let mesh = PolyMesh::read(
            &exported,
            &mut MeshBudget::new(&CancellationToken::default()),
        )
        .unwrap();
        let token = CancellationToken::default();
        token.cancel();
        let mut budget = MeshBudget::new(&token);
        assert_eq!(mesh.validate(&budget), Err(CaseError::Cancelled));
        let labels = "FoamFile { format ascii; class labelList; }\n3(0 1 2)\n";
        let read = Parser::open("owner", labels, &["labelList"], &mut budget)
            .unwrap()
            .whole(Parser::labels);
        assert_eq!(read, Err(CaseError::Cancelled));
        assert!(matches!(
            PolyMesh::read(&exported, &mut MeshBudget::new(&token)),
            Err(CaseError::Cancelled)
        ));
    }
}
