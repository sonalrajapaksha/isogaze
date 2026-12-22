use crate::{CaseError, DISK_BYTES, MeshRegion, RegionKind, RegionName, geometry::*};
use isogaze_core::project::sha256_bytes;
use std::{collections::BTreeMap, fmt::Write, fs, io::Read, ops::Range, path::Path, str::FromStr};

mod decompose;
mod dual;

const FILES: [&str; 6] = [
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

pub(crate) fn invalid(file: &str, detail: impl Into<String>) -> CaseError {
    CaseError::InvalidMesh {
        file: file.into(),
        detail: detail.into(),
    }
}

pub(crate) fn read_text(
    path: &Path,
    label: &str,
    remaining: &mut u64,
) -> Result<String, CaseError> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(*remaining + 1).read_to_end(&mut bytes))
        .map_err(|error| invalid(label, error.to_string()))?;
    *remaining = remaining
        .checked_sub(bytes.len() as u64)
        .ok_or_else(|| invalid(label, format!("mesh exceeds {} bytes", DISK_BYTES / 2)))?;
    String::from_utf8(bytes).map_err(|_| invalid(label, "expected ASCII text"))
}

impl PolyMesh {
    pub(crate) fn read(directory: &Path) -> Result<Self, CaseError> {
        let mut remaining = DISK_BYTES / 2;
        let mut texts = Vec::new();
        for file in FILES {
            texts.push(read_text(&directory.join(file), file, &mut remaining)?);
        }
        let digests: String = texts
            .iter()
            .map(|text| sha256_bytes(text.as_bytes()))
            .collect();
        let points = Parser::open("points", &texts[0], &["vectorField"])?.whole(|parser| {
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
        let faces = Parser::open("faces", &texts[1], &["faceList"])?
            .whole(|parser| parser.list(|parser| parser.list(Parser::number::<usize>)))?;
        let owner = Parser::open("owner", &texts[2], &["labelList"])?
            .whole(|parser| parser.list(Parser::number::<usize>))?;
        let neighbour = Parser::open("neighbour", &texts[3], &["labelList"])?
            .whole(|parser| parser.list(Parser::number::<usize>))?;
        let patches =
            Parser::open("boundary", &texts[4], &["polyBoundaryMesh"])?.whole(|parser| {
                parser.list(|parser| {
                    let name = RegionName::new("boundary", parser.next()?)?;
                    let (mut count, mut start) = (None, None);
                    parser.dictionary(|parser, key| {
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
            })?;
        let zones = Parser::open("cellZones", &texts[5], &["regIOobject", "cellZoneMesh"])?.whole(
            |parser| {
                parser.list(|parser| {
                    let name = RegionName::new("cellZones", parser.next()?)?;
                    let mut cells = None;
                    parser.dictionary(|parser, key| {
                        if key == "cellLabels" {
                            if parser.peek() == Some("List<label>") {
                                parser.next()?;
                            }
                            cells = Some(parser.list(Parser::number::<usize>)?);
                        }
                        Ok(())
                    })?;
                    let cells = cells.ok_or_else(|| parser.error("a zone needs cellLabels"))?;
                    Ok(CellZone { name, cells })
                })
            },
        )?;
        let mesh = Self {
            points,
            faces,
            owner,
            neighbour,
            patches,
            zones,
            sha256: sha256_bytes(digests.as_bytes()),
        };
        mesh.validate()?;
        Ok(mesh)
    }

    fn validate(&self) -> Result<(), CaseError> {
        for (index, face) in self.faces.iter().enumerate() {
            let distinct = face
                .iter()
                .enumerate()
                .all(|(position, point)| !face[..position].contains(point));
            if face.len() < 3 || !distinct || face.iter().any(|&point| point >= self.points.len()) {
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

    fn cell_count(&self) -> usize {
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

    pub(crate) fn rim_edges(&self, patch: &MeshPatch) -> Vec<f64> {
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
            .map(|([a, b], _)| norm(subtract(self.points[a], self.points[b])))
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

struct Parser<'a> {
    file: &'static str,
    rest: &'a str,
}

impl<'a> Parser<'a> {
    fn open(file: &'static str, text: &'a str, classes: &[&str]) -> Result<Self, CaseError> {
        let mut parser = Self { file, rest: text };
        parser.skip_blank()?;
        parser.expect("FoamFile")?;
        let (mut ascii, mut class) = (false, false);
        parser.dictionary(|parser, key| {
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

    fn list<T: Clone>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Result<T, CaseError>,
    ) -> Result<Vec<T>, CaseError> {
        let count: usize = self.number()?;
        if count as u64 > DISK_BYTES / 16 {
            return Err(self.error("list is too long"));
        }
        if self.peek() == Some("{") {
            self.next()?;
            let value = item(self)?;
            self.expect("}")?;
            return Ok(vec![value; count]);
        }
        self.expect("(")?;
        let mut items = Vec::new();
        while self.peek().is_some_and(|token| token != ")") {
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
        mut entry: impl FnMut(&mut Self, &str) -> Result<(), CaseError>,
    ) -> Result<(), CaseError> {
        self.expect("{")?;
        loop {
            let key = self.next()?;
            if key == "}" {
                return Ok(());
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
