use super::{
    ImportFormat, ImportedModel, MAX_IMPORT_BYTES, MAX_IMPORT_LINES, MaterialError, UnitSystem,
    convert, import_abaqus_inp, import_ansys_cdb,
};
use serde::Serialize;
use std::{fs::File, io::Read, path::Path};

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Imported,
    Changed,
    Unsupported,
}

#[derive(Debug, Serialize)]
pub struct Card {
    pub line: usize,
    pub keyword: String,
    pub status: Disposition,
    pub effect: String,
    pub header: String,
    pub records: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Deck {
    pub units: Option<UnitSystem>,
    pub geometry: super::Geometry,
    pub model: ImportedModel,
    pub cards: Vec<Card>,
    pub refusals: Vec<String>,
    #[serde(skip)]
    pub(crate) source: String,
}

impl Deck {
    pub fn can_solve(&self) -> bool {
        self.refusals.is_empty() && self.model.case_v3.is_some()
    }

    pub fn export(&self, path: &Path) -> Result<(), MaterialError> {
        if !self.can_solve() {
            return Err(MaterialError::Invalid(self.refusals.join(". ")));
        }
        let Some(case) = &self.model.case_v3 else {
            return Err(MaterialError::Invalid(self.refusals.join(". ")));
        };
        let mesh = serde_json::json!({"units":self.units,"source": self.source,"format":self.model.format});
        std::fs::create_dir(path)?;
        std::fs::write(path.join("mesh.import.json"), serde_json::to_vec(&mesh)?)?;
        std::fs::write(path.join("case.json"), serde_json::to_vec_pretty(case)?)?;
        Ok(())
    }
}

pub fn inspect_file(path: &Path, units: Option<UnitSystem>) -> Result<Deck, MaterialError> {
    let format = match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "inp" => ImportFormat::AbaqusInp,
        "cdb" => ImportFormat::AnsysCdb,
        _ => return Err(MaterialError::Invalid("Use an .inp or .cdb input".into())),
    };
    if !path.symlink_metadata()?.is_file() {
        return Err(MaterialError::Invalid(
            "The deck must be a regular file".into(),
        ));
    }
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(MaterialError::Invalid(
            "The deck must be a regular file".into(),
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(MaterialError::TooLarge {
            limit: MAX_IMPORT_BYTES,
        });
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| MaterialError::Invalid("A text deck must be UTF-8".into()))?;
    inspect(format, text, units)
}

fn unsupported(keyword: &str) -> &'static str {
    match keyword {
        "*INCLUDE" | "/INPUT" | "*USE" | "*VREAD" | "*CFOPEN" | "/SYS" | "/SYP" | "SYS"
        | "*SYSTEM" => {
            "External files and commands are never followed. Supply a flattened numerical deck."
        }
        "*TIE" | "*CONTACT PAIR" | "*FRICTION" | "*SURFACE BEHAVIOR" | "*SURFACE INTERACTION" => {
            "The interface changes the transfer of load between bodies. Verify its law before solving."
        }
        "*EQUATION" | "*MPC" | "*TRANSFORM" | "*ORIENTATION" => {
            "The constraint or local basis changes the global equations."
        }
        "*AMPLITUDE" | "*DYNAMIC" | "*MODAL DYNAMIC" | "*STEADY STATE DYNAMICS" => {
            "The response depends on the time history or excitation frequency."
        }
        "*PLASTIC" | "*CREEP" | "*HYPERELASTIC" => {
            "The material response cannot be reduced to linear elasticity."
        }
        "*SHELL SECTION" | "*BEAM SECTION" | "*MEMBRANE SECTION" => {
            "The section requires a different stiffness and degrees of freedom."
        }
        "*TEMPERATURE" | "*INITIAL CONDITIONS" | "*HEAT TRANSFER" => {
            "A thermal or initial state changes stresses and deformation."
        }
        "*DLOAD" | "*DSLOAD" | "*CLOAD" | "F" | "SF" | "SFE" => {
            "Load distribution or direction needs an exact native mapping."
        }
        "*BOUNDARY" | "D" => "The support changes admissible motion and reactions.",
        "*STEP" | "*STATIC" | "*FREQUENCY" | "SOLVE" => {
            "A step or control is outside the supported solution sequence."
        }
        _ => {
            "No verified native mapping. Omitting this command could change the model or requested results."
        }
    }
}

fn commands(format: ImportFormat, line: &str) -> Vec<&str> {
    match format {
        ImportFormat::AbaqusInp => vec![line],
        ImportFormat::AnsysCdb => line
            .split('!')
            .next()
            .unwrap_or_default()
            .split('$')
            .map(str::trim)
            .collect(),
    }
}

pub fn inspect(
    format: ImportFormat,
    text: &str,
    units: Option<UnitSystem>,
) -> Result<Deck, MaterialError> {
    if text.len() as u64 > MAX_IMPORT_BYTES {
        return Err(MaterialError::TooLarge {
            limit: MAX_IMPORT_BYTES,
        });
    }
    let mut cards: Vec<Card> = Vec::new();
    let mut refusals = Vec::new();
    let mut expansions = 0usize;
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        if line > MAX_IMPORT_LINES || raw.len() > 65536 {
            return Err(MaterialError::Invalid(format!(
                "Record budget exceeded on line {line}"
            )));
        }
        if raw.as_bytes().contains(&0) {
            return Err(MaterialError::Invalid(format!(
                "Unexpected NUL on line {line}"
            )));
        }
        let physical = raw;
        let raw = raw.trim_start_matches('\u{feff}').trim();
        if raw.is_empty() || raw.starts_with("**") && format == ImportFormat::AbaqusInp {
            continue;
        }
        for field in commands(format, raw) {
            if field.is_empty() {
                continue;
            }
            let is_command = match format {
                ImportFormat::AbaqusInp => field.starts_with('*'),
                ImportFormat::AnsysCdb => field.starts_with(|c: char| {
                    c.is_ascii_alphabetic() || matches!(c, '*' | '/' | '~' | '@' | ':')
                }),
            };
            if !is_command {
                if let Some(last) = cards.last_mut() {
                    if matches!(last.keyword.as_str(), "*NSET" | "*ELSET")
                        && last.header.to_ascii_uppercase().contains("GENERATE")
                    {
                        let mut fields = field.split(',').map(|v| v.trim().parse::<u64>().ok());
                        if let (Some(a), Some(b)) =
                            (fields.next().flatten(), fields.next().flatten())
                        {
                            let stride = fields.next().flatten().unwrap_or(1).max(1);
                            let count = b.saturating_sub(a) / stride;
                            expansions = expansions
                                .saturating_add(usize::try_from(count).unwrap_or(usize::MAX))
                                .saturating_add(1);
                            if expansions > 2_000_000 {
                                return Err(MaterialError::Invalid(format!(
                                    "Generated set budget exceeded on line {line}"
                                )));
                            }
                        }
                    }
                    if format == ImportFormat::AnsysCdb
                        && matches!(last.keyword.as_str(), "NBLOCK" | "EBLOCK" | "CMBLOCK")
                    {
                        last.records.push(
                            physical
                                .split('!')
                                .next()
                                .unwrap_or_default()
                                .trim_end()
                                .into(),
                        );
                    } else {
                        last.records.push(field.into());
                    }
                } else {
                    refusals.push(format!("Line {line}: orphan data before any keyword"));
                }
                continue;
            }
            if cards.len() >= 100_000 {
                return Err(MaterialError::Invalid(format!(
                    "Too many commands at line {line}"
                )));
            }
            let keyword = field
                .split(',')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_uppercase();
            let key = keyword.as_str();
            let (status, effect) = match key {
                "*HEADING" | "/PREP7" | "FINISH" | "/TITLE" | "/COM" => (
                    Disposition::Imported,
                    "Metadata retained without executing input.",
                ),
                "*NODE" | "*ELEMENT"
                    if field.split(',').any(|option| {
                        option
                            .trim_start()
                            .to_ascii_uppercase()
                            .starts_with("INPUT=")
                    }) =>
                {
                    (
                        Disposition::Unsupported,
                        "External node and element files are never read. Supply a self-contained deck.",
                    )
                }
                "*NODE" | "*ELEMENT" | "*NSET" | "*ELSET" | "*MATERIAL" | "*ELASTIC"
                | "*DENSITY" | "*SOLID SECTION" | "*STEP" | "*END STEP" | "*BOUNDARY"
                | "*FREQUENCY" | "*STATIC" | "*SURFACE" | "*CLOAD" | "*DLOAD" | "*DSLOAD" => (
                    Disposition::Imported,
                    "Data retained. Conversion requires the complete validated analysis.",
                ),
                "*NODE FILE" | "*NODE PRINT" | "*EL FILE" | "*EL PRINT" | "*OUTPUT"
                | "*NODE OUTPUT" | "*ELEMENT OUTPUT" => (
                    Disposition::Changed,
                    "Original output selections retained for review. Native result fields and sampling replace file output.",
                ),
                "/SOLU" | "ANTYPE" | "MODOPT" | "SOLVE" | "NBLOCK" | "EBLOCK" | "CMBLOCK" | "N"
                | "EN" | "ET" | "MP" | "MPDATA" | "D" | "F" => (
                    Disposition::Changed,
                    "Archive records retained in source units. CDB conversion requires verified element order and a complete analysis.",
                ),
                _ => (Disposition::Unsupported, unsupported(key)),
            };
            cards.push(Card {
                line,
                keyword,
                status,
                effect: effect.into(),
                header: field.into(),
                records: Vec::new(),
            });
        }
    }
    let mut model = match format {
        ImportFormat::AbaqusInp => import_abaqus_inp(text)?,
        ImportFormat::AnsysCdb => import_ansys_cdb(text)?,
    };
    let geometry = match format {
        ImportFormat::AnsysCdb => super::archive::decode(&cards, &mut refusals),
        ImportFormat::AbaqusInp => super::archive::abaqus(&cards, &mut refusals),
    };
    if !geometry.nodes.is_empty() {
        model.node_count = geometry.nodes.len();
    }
    if !geometry.elements.is_empty() {
        model.element_count = geometry.elements.len();
        model.element_types.clear();
        for el in &geometry.elements {
            *model
                .element_types
                .entry(el.element_type.clone())
                .or_default() += 1;
        }
    }
    for material in &mut model.materials {
        match units {
            Some(UnitSystem::Si) => {}
            Some(UnitSystem::MmNS) => {
                material.elastic_e_pa = material.elastic_e_pa.map(|e| e * 1e6);
                material.density_kg_m3 = material.density_kg_m3.map(|rho| rho * 1e12);
                material.specific_heat_j_kg_k = material.specific_heat_j_kg_k.map(|c| c * 1e-6);
                for point in &mut material.plastic_points {
                    point[1] *= 1e6;
                }
            }
            None => {
                material.elastic_e_pa = None;
                material.density_kg_m3 = None;
                material.specific_heat_j_kg_k = None;
                material.conductivity_w_m_k = None;
            }
        }
    }
    if units.is_none() {
        refusals.push(
            "Choose si or mm-n-s before conversion. Neither format declares a reliable unit system"
                .into(),
        );
    }

    for card in &cards {
        if matches!(card.status, Disposition::Unsupported) {
            refusals.push(format!(
                "Line {} {}: {}",
                card.line, card.keyword, card.effect
            ));
        }
    }
    if let Some(units) = units
        && refusals.is_empty()
    {
        let generated = match format {
            ImportFormat::AbaqusInp => convert::convert(&cards, units),
            ImportFormat::AnsysCdb => convert::archive_case(&cards, &geometry, units),
        };
        match generated {
            Ok((case, _)) => model.case_v3 = Some(case),
            Err(reason) => {
                if let Some(line) = reason
                    .strip_prefix("Line ")
                    .and_then(|tail| tail.split_whitespace().next())
                    .and_then(|v| v.parse::<usize>().ok())
                    && let Some(card) = cards.iter_mut().find(|card| card.line == line)
                {
                    card.status = Disposition::Unsupported;
                    card.effect = reason.clone();
                }
                refusals.push(reason);
            }
        }
    }
    model.report = super::ImportReport::default();
    for card in &cards {
        match card.status {
            Disposition::Unsupported => {
                model
                    .report
                    .record_unsupported(card.line, &card.keyword, &card.effect)
            }
            Disposition::Imported | Disposition::Changed => {
                model
                    .report
                    .record_imported(card.line, &card.keyword, &card.effect)
            }
        }
    }
    Ok(Deck {
        geometry,
        units,
        model,
        cards,
        refusals,
        source: text.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn no_units_means_review_only_and_no_placeholder_force() {
        let text = "*MATERIAL,NAME=M\n*ELASTIC\n210000,.3\n*STEP\n*STATIC\n*END STEP\n";
        let deck = inspect(ImportFormat::AbaqusInp, text, None).unwrap();
        assert!(!deck.can_solve());
        assert!(deck.model.case_v3.is_none());
        assert_eq!(deck.cards.len(), 5);
    }

    #[test]
    fn unknown_physics_includes_and_apdl_are_never_interpreted_as_instructions() {
        let text =
            "*HEADING\n** do nothing\n*INCLUDE, INPUT=../secret.inp\n*UNKNOWN,OPTIONS=1\n4,5\n";
        let deck = inspect(ImportFormat::AbaqusInp, text, Some(UnitSystem::Si)).unwrap();
        assert_eq!(deck.cards.len(), 3);
        assert_eq!(deck.cards[1].line, 3);
        assert!(matches!(deck.cards[1].status, Disposition::Unsupported));
        assert_eq!(deck.cards[2].records, ["4,5"]);
        assert!(!deck.can_solve());
        let archive = inspect(
            ImportFormat::AnsysCdb,
            "/PREP7$/SYS,touch marker\n/INPUT,../x\n",
            Some(UnitSystem::Si),
        )
        .unwrap();
        assert_eq!(archive.cards.len(), 3);
        assert_eq!(archive.cards[1].line, 1);
        assert!(!archive.can_solve());
    }

    #[test]
    fn generated_labels_never_expand_unbounded_ranges() {
        assert!(
            inspect(
                ImportFormat::AbaqusInp,
                "*NSET,NSET=A,GENERATE\n1,18446744073709551615,1\n",
                Some(UnitSystem::Si)
            )
            .is_err()
        );
    }

    #[test]
    fn fixed_width_archive_allows_adjacent_signed_coordinates() {
        let text = "NBLOCK,6,SOLID,1\n(3i8,6e20.13)\n       1       0       0 3.7826539829200E+00 1.2788958692644E+00-1.0220880953640E+00\n-1\n";
        let deck = inspect(ImportFormat::AnsysCdb, text, None).unwrap();
        assert_eq!(deck.geometry.nodes.len(), 1);
        assert!((deck.geometry.nodes[0].coords[2] + 1.022088095364).abs() < 1e-10);
    }

    #[test]
    fn modal_deck_keeps_labels_sections_density_and_scaling_time() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/b27/models/ccx_beamfsms.inp");
        let deck = inspect_file(&path, Some(UnitSystem::MmNS)).unwrap();
        assert!(deck.can_solve(), "{:?}", deck.refusals);
        assert_eq!(deck.geometry.nodes.len(), 261);
        assert_eq!(deck.geometry.elements.len(), 32);
        assert_eq!(deck.geometry.elements[0].nodes.len(), 20);
        let doc = deck.model.case_v3.as_ref().unwrap();
        assert_eq!(doc["steps"][0]["mass_scaling_time_s"], 3e-8);
        assert!((doc["materials"][0]["density_kg_m3"].as_f64().unwrap() - 7800.).abs() < 1e-9);
        assert_eq!(doc["outputs"].as_array().unwrap().len(), 10);
    }

    #[test]
    fn visible_source_hashes_and_independent_command_locations_are_exact() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/b27");
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("manifest.json")).unwrap()).unwrap();
        let expected: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("command-inventory.json")).unwrap())
                .unwrap();
        let entries = manifest["models"].as_array().unwrap();
        assert_eq!(entries.len(), 40);
        let mut keywords = 0;
        for entry in entries {
            let name = entry["file"].as_str().unwrap();
            let path = root.join("models").join(name);
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(
                isogaze_core::project::sha256_bytes(&bytes),
                entry["sha256"],
                "{name}"
            );
            let deck = inspect_file(&path, Some(UnitSystem::MmNS)).unwrap();
            assert_eq!(
                deck.cards.len(),
                expected["labels"][name].as_array().unwrap().len(),
                "{name}"
            );
            for (card, pair) in deck
                .cards
                .iter()
                .zip(expected["labels"][name].as_array().unwrap())
            {
                assert_eq!(card.line, pair[0].as_u64().unwrap() as usize, "{name}");
                assert_eq!(card.keyword, pair[1], "{name}");
                assert!(!card.effect.is_empty());
            }
            keywords += deck.cards.len();
            assert_eq!(deck.can_solve(), deck.model.case_v3.is_some());
        }
        assert_eq!(keywords, 983);
    }

    #[test]
    fn native_mesh_reader_refuses_an_inserted_external_command() {
        let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/b27/models/ccx_beamfsms.inp");
        let text = std::fs::read_to_string(input).unwrap();
        let injected = text.replace("*STEP", "*INCLUDE,INPUT=outside.inp\n*STEP");
        let report = inspect(ImportFormat::AbaqusInp, &injected, Some(UnitSystem::MmNS)).unwrap();
        assert!(!report.can_solve());
        assert!(report.model.case_v3.is_none());
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("bad.import.json");
        let mesh = serde_json::json!({"format":"abaqus_inp","units":"mm-n-s","source":injected});
        std::fs::write(&file, serde_json::to_vec(&mesh).unwrap()).unwrap();
        assert!(super::convert::read(&file).is_err());
    }

    #[test]
    fn mapdl_solid187_round_trip_rebuilds_the_v3_modal_mesh() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/modal-tet.cdb");
        let deck = inspect_file(&path, Some(UnitSystem::Si)).unwrap();
        assert!(deck.can_solve(), "{:?}", deck.refusals);
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("native");
        deck.export(&output).unwrap();
        let mesh = super::convert::read(&output.join("mesh.import.json")).unwrap();
        assert_eq!(mesh.points.len(), 10);
        assert_eq!(mesh.volumes[0].1, [0]);
        assert_eq!(deck.geometry.material_by_element[&1], 1);
        assert_eq!(deck.model.case_v3.as_ref().unwrap()["steps"][0]["modes"], 2);
    }

    #[test]
    fn solid_face_pressure_is_converted_to_pascal_without_inventing_nodal_forces() {
        let text = "*NODE
1,0,0,0
2,1,0,0
3,0,1,0
4,0,0,1
5,.5,0,0
6,.5,.5,0
7,0,.5,0
8,0,0,.5
9,.5,0,.5
10,0,.5,.5
*ELEMENT,TYPE=C3D10,ELSET=ALL
31,1,2,3,4,5,6,7,8,9,10
*NSET,NSET=ROOT
1,2,3,5,6,7
*MATERIAL,NAME=METAL
*ELASTIC
210000,0.3
*SOLID SECTION,ELSET=ALL,MATERIAL=METAL
*BOUNDARY
ROOT,1,3
*STEP
*STATIC
*DLOAD
ALL,P3,5
*END STEP";
        let deck = inspect(ImportFormat::AbaqusInp, text, Some(UnitSystem::MmNS)).unwrap();
        assert!(deck.can_solve(), "{:?}", deck.refusals);
        let native = deck.model.case_v3.as_ref().unwrap();
        assert!(
            native["steps"][0]["conditions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["pressure_pa"] == 5e6)
        );
        let named = text
            .replace("*STEP", "*SURFACE,TYPE=ELEMENT,NAME=RIM\nALL,S3\n*STEP")
            .replace("*DLOAD\nALL,P3,5", "*DSLOAD\nRIM,P,5");
        let other = inspect(ImportFormat::AbaqusInp, &named, Some(UnitSystem::MmNS)).unwrap();
        assert_eq!(other.model.case_v3, deck.model.case_v3);
        let changed = text.replace("ALL,P3,5", "ALL,GRAV,9.81");
        let invalid = inspect(ImportFormat::AbaqusInp, &changed, Some(UnitSystem::MmNS)).unwrap();
        assert!(!invalid.can_solve());
    }

    #[test]
    fn mm_n_s_scales_plastic_stress_and_deck_json_omits_source() {
        let text = "*MATERIAL,NAME=STEEL\n*ELASTIC\n210000,0.3\n*PLASTIC\n250,0.0\n350,0.05\n";
        let mm = inspect(ImportFormat::AbaqusInp, text, Some(UnitSystem::MmNS)).unwrap();
        assert_eq!(mm.model.materials.len(), 1);
        assert_eq!(
            mm.model.materials[0].plastic_points,
            vec![[0.0, 250e6], [0.05, 350e6]]
        );
        let si = inspect(ImportFormat::AbaqusInp, text, Some(UnitSystem::Si)).unwrap();
        assert_eq!(
            si.model.materials[0].plastic_points,
            vec![[0.0, 250.0], [0.05, 350.0]]
        );
        let json = serde_json::to_value(&mm).unwrap();
        assert!(json.get("source").is_none());
    }
}
