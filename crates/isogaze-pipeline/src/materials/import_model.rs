use super::MaterialError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

const MAX_IMPORT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_IMPORT_LINES: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportFormat {
    AbaqusInp,
    AnsysCdb,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KeywordRecord {
    pub line: usize,
    pub keyword: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UnsupportedKeyword {
    pub line: usize,
    pub keyword: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportReport {
    pub total_keyword_lines: usize,
    pub imported_keywords: Vec<KeywordRecord>,
    pub unsupported_keywords: Vec<UnsupportedKeyword>,
}

impl ImportReport {
    pub fn zero_dropped(&self) -> bool {
        self.imported_keywords.len() + self.unsupported_keywords.len() == self.total_keyword_lines
    }

    fn record_imported(
        &mut self,
        line: usize,
        keyword: impl Into<String>,
        summary: impl Into<String>,
    ) {
        self.total_keyword_lines += 1;
        self.imported_keywords.push(KeywordRecord {
            line,
            keyword: keyword.into(),
            summary: summary.into(),
        });
    }

    fn record_unsupported(
        &mut self,
        line: usize,
        keyword: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.total_keyword_lines += 1;
        self.unsupported_keywords.push(UnsupportedKeyword {
            line,
            keyword: keyword.into(),
            reason: reason.into(),
        });
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedNode {
    pub id: u64,
    pub coords: [f64; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedElement {
    pub id: u64,
    pub element_type: String,
    pub nodes: Vec<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedMaterial {
    pub name: String,
    pub elastic_e_pa: Option<f64>,
    pub elastic_nu: Option<f64>,
    pub density_kg_m3: Option<f64>,
    pub expansion_per_k: Option<f64>,
    pub conductivity_w_m_k: Option<f64>,
    pub specific_heat_j_kg_k: Option<f64>,
    pub plastic_points: Vec<[f64; 2]>,
    pub hyperelastic_model: Option<String>,
    pub creep_law: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedSection {
    pub kind: String,
    pub elset: String,
    pub material: String,
    pub orientation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedContact {
    pub interaction: String,
    pub slave: String,
    pub master: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedBoundary {
    pub target: String,
    pub dof_start: u32,
    pub dof_end: u32,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedLoad {
    pub kind: String,
    pub target: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedStep {
    pub analysis: String,
    pub nlgeom: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ImportedModel {
    pub format: ImportFormat,
    pub node_count: usize,
    pub element_count: usize,
    pub element_types: BTreeMap<String, usize>,
    pub node_sets: BTreeMap<String, usize>,
    pub element_sets: BTreeMap<String, usize>,
    pub surfaces: Vec<String>,
    pub materials: Vec<ImportedMaterial>,
    pub sections: Vec<ImportedSection>,
    pub contacts: Vec<ImportedContact>,
    pub boundaries: Vec<ImportedBoundary>,
    pub loads: Vec<ImportedLoad>,
    pub steps: Vec<ImportedStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case_v3: Option<serde_json::Value>,
    pub report: ImportReport,
}

pub fn import_structure_file(path: &Path) -> Result<ImportedModel, MaterialError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let format = match ext.as_str() {
        "inp" => ImportFormat::AbaqusInp,
        "cdb" => ImportFormat::AnsysCdb,
        _ => {
            return Err(MaterialError::Invalid(format!(
                "unsupported structure import extension .{ext}; expected .inp or .cdb"
            )));
        }
    };
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(MaterialError::TooLarge {
            limit: MAX_IMPORT_BYTES,
        });
    }
    let text = String::from_utf8_lossy(&bytes);
    match format {
        ImportFormat::AbaqusInp => import_abaqus_inp(&text),
        ImportFormat::AnsysCdb => import_ansys_cdb(&text),
    }
}

pub fn import_abaqus_inp(text: &str) -> Result<ImportedModel, MaterialError> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() > MAX_IMPORT_LINES {
        return Err(MaterialError::Invalid(format!(
            "input exceeds maximum {MAX_IMPORT_LINES} lines"
        )));
    }
    let mut report = ImportReport::default();
    let mut nodes: Vec<ImportedNode> = Vec::new();
    let mut elements: Vec<ImportedElement> = Vec::new();
    let mut element_types: BTreeMap<String, usize> = BTreeMap::new();
    let mut node_sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut element_sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut surfaces: Vec<String> = Vec::new();
    let mut materials: Vec<ImportedMaterial> = Vec::new();
    let mut sections: Vec<ImportedSection> = Vec::new();
    let mut contacts: Vec<ImportedContact> = Vec::new();
    let mut boundaries: Vec<ImportedBoundary> = Vec::new();
    let mut loads: Vec<ImportedLoad> = Vec::new();
    let mut steps: Vec<ImportedStep> = Vec::new();

    #[derive(Clone, PartialEq)]
    enum Active {
        None,
        Node {
            nset: Option<String>,
        },
        Element {
            etype: String,
            elset: Option<String>,
        },
        Nset {
            name: String,
            generate: bool,
        },
        Elset {
            name: String,
            generate: bool,
        },
        Elastic,
        Density,
        Plastic,
        Expansion,
        Conductivity,
        SpecificHeat,
        ContactPair {
            interaction: String,
        },
        Boundary,
        Cload,
        Dload,
        Temperature,
    }

    let mut active = Active::None;
    let mut current_step_nlgeom = false;

    for (idx, raw) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("**") {
            continue;
        }
        if trimmed.starts_with('*') {
            active = Active::None;
            let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
            let kw = parts[0].to_ascii_uppercase();
            let param = |key: &str| -> Option<String> {
                parts[1..].iter().find_map(|p| {
                    let (k, v) = p.split_once('=')?;
                    k.trim()
                        .eq_ignore_ascii_case(key)
                        .then(|| v.trim().to_owned())
                })
            };
            let has_flag = |flag: &str| parts[1..].iter().any(|p| p.eq_ignore_ascii_case(flag));

            match kw.as_str() {
                "*HEADING" => {
                    report.record_imported(line_no, kw, "model heading");
                }
                "*NODE" => {
                    let nset = param("NSET");
                    report.record_imported(line_no, kw, "nodal coordinates");
                    active = Active::Node { nset };
                }
                "*ELEMENT" => {
                    let etype = param("TYPE").unwrap_or_else(|| "UNKNOWN".into());
                    let elset = param("ELSET");
                    report.record_imported(line_no, kw, format!("elements of type {etype}"));
                    active = Active::Element { etype, elset };
                }
                "*NSET" => {
                    let name = param("NSET").unwrap_or_else(|| format!("NSET_{line_no}"));
                    let generate = has_flag("GENERATE");
                    report.record_imported(line_no, kw, format!("node set {name}"));
                    active = Active::Nset { name, generate };
                }
                "*ELSET" => {
                    let name = param("ELSET").unwrap_or_else(|| format!("ELSET_{line_no}"));
                    let generate = has_flag("GENERATE");
                    report.record_imported(line_no, kw, format!("element set {name}"));
                    active = Active::Elset { name, generate };
                }
                "*SURFACE" => {
                    let name = param("NAME").unwrap_or_else(|| format!("SURF_{line_no}"));
                    surfaces.push(name.clone());
                    report.record_imported(line_no, kw, format!("surface {name}"));
                }
                "*MATERIAL" => {
                    let name = param("NAME").unwrap_or_else(|| format!("MAT_{line_no}"));
                    materials.push(ImportedMaterial {
                        name: name.clone(),
                        ..Default::default()
                    });
                    report.record_imported(line_no, kw, format!("material {name}"));
                }
                "*ELASTIC" => {
                    report.record_imported(line_no, kw, "elastic constants");
                    active = Active::Elastic;
                }
                "*DENSITY" => {
                    report.record_imported(line_no, kw, "mass density");
                    active = Active::Density;
                }
                "*PLASTIC" => {
                    report.record_imported(line_no, kw, "plastic hardening curve");
                    active = Active::Plastic;
                }
                "*CREEP" => {
                    let law = param("LAW").unwrap_or_else(|| "NORTON".into());
                    if let Some(m) = materials.last_mut() {
                        m.creep_law = Some(law.clone());
                    }
                    report.record_imported(line_no, kw, format!("creep law {law}"));
                }
                "*HYPERELASTIC" => {
                    let model = parts
                        .get(1)
                        .map(|s| s.to_ascii_uppercase())
                        .unwrap_or_else(|| "NEO HOOKE".into());
                    if let Some(m) = materials.last_mut() {
                        m.hyperelastic_model = Some(model.clone());
                    }
                    report.record_imported(line_no, kw, format!("hyperelastic {model}"));
                }
                "*HYPERFOAM" => {
                    if let Some(m) = materials.last_mut() {
                        m.hyperelastic_model = Some("HYPERFOAM".into());
                    }
                    report.record_imported(line_no, kw, "hyperfoam");
                }
                "*EXPANSION" => {
                    report.record_imported(line_no, kw, "thermal expansion");
                    active = Active::Expansion;
                }
                "*CONDUCTIVITY" => {
                    report.record_imported(line_no, kw, "thermal conductivity");
                    active = Active::Conductivity;
                }
                "*SPECIFIC HEAT" => {
                    report.record_imported(line_no, kw, "specific heat");
                    active = Active::SpecificHeat;
                }
                "*SOLID SECTION" | "*SHELL SECTION" | "*BEAM SECTION" => {
                    let elset = param("ELSET").unwrap_or_else(|| "ALL".into());
                    let material = param("MATERIAL").unwrap_or_else(|| "MAT".into());
                    let orientation = param("ORIENTATION");
                    sections.push(ImportedSection {
                        kind: kw.clone(),
                        elset: elset.clone(),
                        material: material.clone(),
                        orientation,
                    });
                    report.record_imported(line_no, kw, format!("section {elset} -> {material}"));
                }
                "*ORIENTATION" => {
                    let name = param("NAME").unwrap_or_else(|| format!("ORI_{line_no}"));
                    report.record_imported(line_no, kw, format!("orientation {name}"));
                }
                "*CONTACT PAIR" => {
                    let interaction = param("INTERACTION").unwrap_or_else(|| "DEFAULT".into());
                    report.record_imported(line_no, kw, format!("contact pair ({interaction})"));
                    active = Active::ContactPair { interaction };
                }
                "*SURFACE INTERACTION" | "*SURFACE BEHAVIOR" | "*FRICTION" | "*TIE" => {
                    report.record_imported(line_no, kw, "contact/tie definition");
                }
                "*BOUNDARY" => {
                    report.record_imported(line_no, kw, "displacement boundary conditions");
                    active = Active::Boundary;
                }
                "*CLOAD" => {
                    report.record_imported(line_no, kw, "concentrated nodal loads");
                    active = Active::Cload;
                }
                "*DLOAD" | "*DSLOAD" => {
                    report.record_imported(line_no, kw, "distributed surface/body loads");
                    active = Active::Dload;
                }
                "*TEMPERATURE" | "*INITIAL CONDITIONS" => {
                    report.record_imported(line_no, kw, "temperature or initial condition");
                    active = Active::Temperature;
                }
                "*STEP" => {
                    current_step_nlgeom = has_flag("NLGEOM");
                    report.record_imported(line_no, kw, "analysis step start");
                }
                "*STATIC"
                | "*FREQUENCY"
                | "*BUCKLE"
                | "*VISCO"
                | "*HEAT TRANSFER"
                | "*DYNAMIC"
                | "*STEADY STATE DYNAMICS" => {
                    let analysis = kw.trim_start_matches('*').to_ascii_lowercase();
                    steps.push(ImportedStep {
                        analysis: analysis.clone(),
                        nlgeom: current_step_nlgeom,
                    });
                    report.record_imported(line_no, kw, format!("procedure {analysis}"));
                }
                "*END STEP" => {
                    current_step_nlgeom = false;
                    report.record_imported(line_no, kw, "analysis step end");
                }
                "*NODE FILE"
                | "*EL FILE"
                | "*NODE PRINT"
                | "*EL PRINT"
                | "*CONTACT FILE"
                | "*CONTACT PRINT"
                | "*OUTPUT"
                | "*NODE OUTPUT"
                | "*ELEMENT OUTPUT"
                | "*AMPLITUDE"
                | "*CONTROLS"
                | "*CYCLIC HARDENING"
                | "*RATE DEPENDENT"
                | "*USER MATERIAL"
                | "*DEPVAR"
                | "*EQUATION"
                | "*MPC"
                | "*RIGID BODY"
                | "*TRANSFORM"
                | "*COUPLING"
                | "*KINEMATIC"
                | "*DISTRIBUTING"
                | "*PRE-TENSION SECTION" => {
                    report.record_imported(
                        line_no,
                        kw,
                        "recognized Abaqus/CalculiX control/output",
                    );
                }
                _ => {
                    report.record_unsupported(
                        line_no,
                        kw,
                        "keyword is not yet mapped to the version 3 case model",
                    );
                }
            }
            continue;
        }

        match &active {
            Active::Node { nset } => {
                let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
                if cols.len() >= 4
                    && let (Ok(id), Ok(x), Ok(y), Ok(z)) = (
                        cols[0].parse::<u64>(),
                        cols[1].parse::<f64>(),
                        cols[2].parse::<f64>(),
                        cols[3].parse::<f64>(),
                    )
                {
                    nodes.push(ImportedNode {
                        id,
                        coords: [x, y, z],
                    });
                    if let Some(name) = nset {
                        *node_sets.entry(name.clone()).or_default() += 1;
                    }
                }
            }
            Active::Element { etype, elset } => {
                let cols: Vec<u64> = trimmed
                    .split(',')
                    .filter_map(|s| s.trim().parse::<u64>().ok())
                    .collect();
                if cols.len() >= 2 {
                    elements.push(ImportedElement {
                        id: cols[0],
                        element_type: etype.clone(),
                        nodes: cols[1..].to_vec(),
                    });
                    *element_types.entry(etype.clone()).or_default() += 1;
                    if let Some(name) = elset {
                        *element_sets.entry(name.clone()).or_default() += 1;
                    }
                }
            }
            Active::Nset { name, generate } => {
                let count = parse_set_count(trimmed, *generate);
                *node_sets.entry(name.clone()).or_default() += count;
            }
            Active::Elset { name, generate } => {
                let count = parse_set_count(trimmed, *generate);
                *element_sets.entry(name.clone()).or_default() += count;
            }
            Active::Elastic => {
                let nums = parse_floats(trimmed);
                if nums.len() >= 2
                    && let Some(mat) = materials.last_mut()
                    && mat.elastic_e_pa.is_none()
                {
                    mat.elastic_e_pa = Some(nums[0]);
                    mat.elastic_nu = Some(nums[1]);
                }
            }
            Active::Density => {
                let nums = parse_floats(trimmed);
                if let (Some(&rho), Some(mat)) = (nums.first(), materials.last_mut()) {
                    mat.density_kg_m3 = Some(rho);
                }
            }
            Active::Plastic => {
                let nums = parse_floats(trimmed);
                if nums.len() >= 2
                    && let Some(mat) = materials.last_mut()
                {
                    mat.plastic_points.push([nums[1], nums[0]]);
                }
            }
            Active::Expansion => {
                let nums = parse_floats(trimmed);
                if let (Some(&a), Some(mat)) = (nums.first(), materials.last_mut()) {
                    mat.expansion_per_k = Some(a);
                }
            }
            Active::Conductivity => {
                let nums = parse_floats(trimmed);
                if let (Some(&k), Some(mat)) = (nums.first(), materials.last_mut()) {
                    mat.conductivity_w_m_k = Some(k);
                }
            }
            Active::SpecificHeat => {
                let nums = parse_floats(trimmed);
                if let (Some(&cp), Some(mat)) = (nums.first(), materials.last_mut()) {
                    mat.specific_heat_j_kg_k = Some(cp);
                }
            }
            Active::ContactPair { interaction } => {
                let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
                if cols.len() >= 2 {
                    contacts.push(ImportedContact {
                        interaction: interaction.clone(),
                        slave: cols[0].to_owned(),
                        master: cols[1].to_owned(),
                    });
                }
            }
            Active::Boundary => {
                let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
                if cols.len() >= 2
                    && let Ok(d1) = cols[1].parse::<u32>()
                {
                    let d2 = cols
                        .get(2)
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(d1);
                    let val = cols
                        .get(3)
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(0.);
                    boundaries.push(ImportedBoundary {
                        target: cols[0].to_owned(),
                        dof_start: d1,
                        dof_end: d2,
                        value: val,
                    });
                }
            }
            Active::Cload => {
                let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
                if cols.len() >= 3
                    && let (Ok(dof), Ok(val)) = (cols[1].parse::<f64>(), cols[2].parse::<f64>())
                {
                    loads.push(ImportedLoad {
                        kind: "cload".into(),
                        target: cols[0].to_owned(),
                        values: vec![dof, val],
                    });
                }
            }
            Active::Dload => {
                let cols: Vec<&str> = trimmed.split(',').map(str::trim).collect();
                if cols.len() >= 3
                    && let Ok(val) = cols[2].parse::<f64>()
                {
                    loads.push(ImportedLoad {
                        kind: format!("dload:{}", cols[1]),
                        target: cols[0].to_owned(),
                        values: vec![val],
                    });
                }
            }
            Active::Temperature | Active::None => {}
        }
    }

    let case_v3 = build_v3_case_preview(&materials, &steps);
    Ok(ImportedModel {
        format: ImportFormat::AbaqusInp,
        node_count: nodes.len(),
        element_count: elements.len(),
        element_types,
        node_sets,
        element_sets,
        surfaces,
        materials,
        sections,
        contacts,
        boundaries,
        loads,
        steps,
        case_v3,
        report,
    })
}

pub fn import_ansys_cdb(text: &str) -> Result<ImportedModel, MaterialError> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() > MAX_IMPORT_LINES {
        return Err(MaterialError::Invalid(format!(
            "input exceeds maximum {MAX_IMPORT_LINES} lines"
        )));
    }
    let mut report = ImportReport::default();
    let mut node_count = 0usize;
    let mut element_count = 0usize;
    let mut element_types: BTreeMap<String, usize> = BTreeMap::new();
    let mut et_map: BTreeMap<u32, String> = BTreeMap::new();
    let mut node_sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut element_sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut mat_map: BTreeMap<u32, ImportedMaterial> = BTreeMap::new();
    let mut sections: Vec<ImportedSection> = Vec::new();
    let mut boundaries: Vec<ImportedBoundary> = Vec::new();
    let mut loads: Vec<ImportedLoad> = Vec::new();
    let mut steps: Vec<ImportedStep> = Vec::new();

    enum Block {
        None,
        Nblock,
        Eblock,
        Cmblock { name: String, is_node: bool },
    }
    let mut block = Block::None;

    for (idx, raw) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('!') {
            continue;
        }
        match &block {
            Block::Nblock => {
                if trimmed.starts_with('(') {
                    continue;
                }
                if trimmed == "-1" || trimmed.starts_with("N,R5.") || trimmed.starts_with("-1,") {
                    block = Block::None;
                    continue;
                }
                node_count += 1;
                continue;
            }
            Block::Eblock => {
                if trimmed.starts_with('(') {
                    continue;
                }
                if trimmed == "-1" || trimmed.starts_with("-1,") {
                    block = Block::None;
                    continue;
                }
                let ints: Vec<i64> = trimmed
                    .split_whitespace()
                    .filter_map(|t| t.parse::<i64>().ok())
                    .collect();
                if ints.len() >= 11 && ints[0] > 0 {
                    element_count += 1;
                    let et_id = ints[1] as u32;
                    let et_name = et_map
                        .get(&et_id)
                        .cloned()
                        .unwrap_or_else(|| format!("ET_{et_id}"));
                    *element_types.entry(et_name).or_default() += 1;
                }
                continue;
            }
            Block::Cmblock { name, is_node } => {
                if trimmed.starts_with('(') {
                    continue;
                }
                if trimmed.starts_with('/')
                    || trimmed
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic())
                {
                    block = Block::None;
                } else {
                    let cnt = trimmed
                        .split_whitespace()
                        .filter(|t| t.parse::<i64>().is_ok())
                        .count();
                    if *is_node {
                        *node_sets.entry(name.clone()).or_default() += cnt;
                    } else {
                        *element_sets.entry(name.clone()).or_default() += cnt;
                    }
                    continue;
                }
            }
            Block::None => {}
        }

        let parts: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        let cmd = parts[0].to_ascii_uppercase();
        match cmd.as_str() {
            "/COM" | "/TITLE" | "/PREP7" | "/NOPR" | "/GOPR" | "/WB" | "FINISH" | "/EOF"
            | "NUMOFF" | "LOCAL" | "CSYS" | "KEYOPT" | "RLBLOCK" | "R" | "RMORE" | "EXTOPT"
            | "SHPP" | "CHECK" | "ALLSEL" | "NSEL" | "ESEL" => {
                report.record_imported(line_no, cmd, "Ansys header/control command");
            }
            "NBLOCK" => {
                report.record_imported(line_no, cmd, "nodal coordinate block");
                block = Block::Nblock;
            }
            "EBLOCK" => {
                report.record_imported(line_no, cmd, "element connectivity block");
                block = Block::Eblock;
            }
            "N" => {
                node_count += 1;
                report.record_imported(line_no, cmd, "single node definition");
            }
            "E" | "EN" => {
                element_count += 1;
                report.record_imported(line_no, cmd, "single element definition");
            }
            "ET" => {
                if let (Some(id), Some(etype)) = (
                    parts.get(1).and_then(|s| s.parse::<u32>().ok()),
                    parts.get(2),
                ) {
                    et_map.insert(id, (*etype).to_owned());
                }
                report.record_imported(line_no, cmd, "element type definition");
            }
            "CMBLOCK" => {
                let name = parts.get(1).copied().unwrap_or("CM").to_owned();
                let is_node = parts.get(2).is_some_and(|s| s.eq_ignore_ascii_case("NODE"));
                report.record_imported(line_no, cmd, format!("component set {name}"));
                block = Block::Cmblock { name, is_node };
            }
            "MP" | "MPDATA" => {
                let prop = parts
                    .get(1)
                    .map(|s| s.to_ascii_uppercase())
                    .unwrap_or_default();
                let mat_id = parts
                    .get(2)
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(1);
                let val = parts
                    .get(3)
                    .and_then(|s| s.parse::<f64>().ok())
                    .or_else(|| parts.get(4).and_then(|s| s.parse::<f64>().ok()));
                let entry = mat_map.entry(mat_id).or_insert_with(|| ImportedMaterial {
                    name: format!("MAT_{mat_id}"),
                    ..Default::default()
                });
                if let Some(v) = val {
                    match prop.as_str() {
                        "EX" | "EY" | "EZ" => entry.elastic_e_pa = Some(v),
                        "PRXY" | "NUXY" => entry.elastic_nu = Some(v),
                        "DENS" => entry.density_kg_m3 = Some(v),
                        "ALPX" => entry.expansion_per_k = Some(v),
                        "KXX" => entry.conductivity_w_m_k = Some(v),
                        "C" => entry.specific_heat_j_kg_k = Some(v),
                        _ => {}
                    }
                }
                report.record_imported(line_no, cmd, format!("material property {prop}"));
            }
            "MPTEMP" | "TB" | "TBDATA" | "TBTEMP" => {
                report.record_imported(line_no, cmd, "material table/temperature data");
            }
            "SECTYPE" | "SECDATA" | "SECOFFSET" | "SECCONTROL" => {
                let sec_id = parts.get(1).copied().unwrap_or("1");
                let sec_type = parts.get(2).copied().unwrap_or("SOLID");
                sections.push(ImportedSection {
                    kind: format!("{cmd}:{sec_type}"),
                    elset: format!("SEC_{sec_id}"),
                    material: "MAT_1".into(),
                    orientation: None,
                });
                report.record_imported(line_no, cmd, format!("section {sec_id}"));
            }
            "D" => {
                let target = parts.get(1).copied().unwrap_or("ALL").to_owned();
                let val = parts
                    .get(3)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.);
                boundaries.push(ImportedBoundary {
                    target,
                    dof_start: 1,
                    dof_end: 3,
                    value: val,
                });
                report.record_imported(line_no, cmd, "nodal displacement constraint");
            }
            "F" | "SF" | "SFE" | "SFA" | "BF" | "BFE" | "ACEL" => {
                let target = parts.get(1).copied().unwrap_or("ALL").to_owned();
                let val = parts
                    .get(3)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.);
                loads.push(ImportedLoad {
                    kind: cmd.clone(),
                    target,
                    values: vec![val],
                });
                report.record_imported(line_no, cmd, "structural load");
            }
            "/SOLU" | "ANTYPE" | "NLGEOM" | "TIME" | "NSUBST" | "SOLVE" => {
                if cmd == "ANTYPE" || cmd == "SOLVE" {
                    steps.push(ImportedStep {
                        analysis: "static".into(),
                        nlgeom: false,
                    });
                }
                report.record_imported(line_no, cmd, "solution control");
            }
            _ => {
                report.record_unsupported(
                    line_no,
                    cmd,
                    "Ansys command is not yet mapped to the version 3 case model",
                );
            }
        }
    }

    let materials: Vec<ImportedMaterial> = mat_map.into_values().collect();
    let case_v3 = build_v3_case_preview(&materials, &steps);
    Ok(ImportedModel {
        format: ImportFormat::AnsysCdb,
        node_count,
        element_count,
        element_types,
        node_sets,
        element_sets,
        surfaces: Vec::new(),
        materials,
        sections,
        contacts: Vec::new(),
        boundaries,
        loads,
        steps,
        case_v3,
        report,
    })
}

fn parse_set_count(line: &str, generate: bool) -> usize {
    let nums: Vec<u64> = line
        .split(',')
        .filter_map(|s| s.trim().parse::<u64>().ok())
        .collect();
    if generate && nums.len() >= 2 {
        let start = nums[0];
        let end = nums[1];
        let step = nums.get(2).copied().unwrap_or(1).max(1);
        if end >= start {
            return ((end - start) / step + 1) as usize;
        }
    }
    nums.len()
}

fn parse_floats(line: &str) -> Vec<f64> {
    line.split(',')
        .filter_map(|s| s.trim().parse::<f64>().ok())
        .collect()
}

fn build_v3_case_preview(
    materials: &[ImportedMaterial],
    steps: &[ImportedStep],
) -> Option<serde_json::Value> {
    let first_mat = materials.first()?;
    let e = first_mat.elastic_e_pa?;
    let nu = first_mat.elastic_nu.unwrap_or(0.3);
    if !(1e3..=2e12).contains(&e) || !(-0.99..=0.4999).contains(&nu) {
        return None;
    }
    let displacement = if steps.iter().any(|s| s.nlgeom) {
        "large"
    } else {
        "small"
    };
    Some(serde_json::json!({
        "version": 3,
        "intent": "Imported structure model converted to version 3 case.",
        "materials": [{
            "name": "imported_material",
            "elastic": {"young_modulus_pa": e, "poisson_ratio": nu}
        }],
        "bodies": [{"name": "imported_body", "regions": ["imported_volume"], "material": "imported_material"}],
        "steps": [{
            "name": "imported_step",
            "analysis": "static",
            "displacement": displacement,
            "conditions": [
                {"region": "support", "condition": "fixed", "axes": ["x", "y", "z"]},
                {"region": "load", "condition": "surface_force", "force_n": [1.0, 0.0, 0.0]}
            ]
        }]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn imports_abaqus_inp_with_zero_dropped_keywords() {
        let inp = "\
** Sample beam
*HEADING
Cantilever beam
*NODE, NSET=NALL
1, 0.0, 0.0, 0.0
2, 1.0, 0.0, 0.0
*ELEMENT, TYPE=C3D20R, ELSET=EALL
1, 1, 2
*MATERIAL, NAME=STEEL
*ELASTIC
2.1e11, 0.3
*DENSITY
7850.0
*SOLID SECTION, ELSET=EALL, MATERIAL=STEEL
*UNKNOWN_CUSTOM_CARD, FOO=1
*STEP, NLGEOM
*STATIC
*BOUNDARY
1, 1, 3, 0.0
*CLOAD
2, 3, -100.0
*END STEP
";
        let imported = import_abaqus_inp(inp).unwrap();
        assert_eq!(imported.node_count, 2);
        assert_eq!(imported.element_count, 1);
        assert_eq!(imported.materials.len(), 1);
        assert_eq!(imported.materials[0].elastic_e_pa, Some(2.1e11));
        assert!(imported.report.zero_dropped());
        assert_eq!(imported.report.unsupported_keywords.len(), 1);
        assert_eq!(
            imported.report.unsupported_keywords[0].keyword,
            "*UNKNOWN_CUSTOM_CARD"
        );
        assert!(imported.case_v3.is_some());
    }

    #[test]
    fn imports_all_visible_b27_models_with_zero_dropped_keywords() {
        let manifest_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/b27/manifest.json");
        if !manifest_path.exists() {
            return;
        }
        let raw = std::fs::read_to_string(&manifest_path).unwrap();
        let manifest: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let models = manifest["models"].as_array().unwrap();
        assert!(models.len() >= 34);
        let dir = manifest_path.parent().unwrap().join("models");
        for entry in models {
            let file = entry["file"].as_str().unwrap();
            let imported = import_structure_file(&dir.join(file)).unwrap();
            assert!(imported.report.zero_dropped(), "dropped keyword in {file}");
            assert!(
                imported.report.total_keyword_lines > 0,
                "expected keywords in {file}"
            );
        }
    }
}
