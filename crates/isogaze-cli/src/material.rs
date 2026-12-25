use crate::{CliError, EXIT_INVALID_INPUT, EXIT_RUNTIME_IO};
use isogaze_pipeline::materials::{
    CustomSolidInput, MaterialError, MaterialOperatingConditions, MaterialRank, MaterialRecord,
    TestDataset, build_custom_solid_record, builtin_library, find_builtin, fit_test_data,
    import_structure_file, resolve_material,
};
use serde::Serialize;
use std::{fs, path::Path};

const MATERIAL_USAGE: &str = "usage: isogaze material list | show <id-or-file> | resolve <id-or-file> [--temperature-k <K>] [--thickness-m <m>] | fit <test-data.json> | import <model.inp|model.cdb> | custom ...";

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match refs.as_slice() {
        ["list"] => list(),
        ["show", target] => show(target),
        ["resolve", target, rest @ ..] => resolve(target, rest),
        ["fit", target] => fit(target),
        ["import", target] => import_model(target),
        ["custom", rest @ ..] => custom(rest),
        _ => Err(CliError::invalid(MATERIAL_USAGE)),
    }
}

fn fit(target: &str) -> Result<(), CliError> {
    let raw = fs::read_to_string(target).map_err(|error| CliError {
        code: EXIT_RUNTIME_IO,
        message: error.to_string(),
    })?;
    let dataset: TestDataset = serde_json::from_str(&raw)
        .map_err(|error| CliError::invalid(format!("invalid test dataset: {error}")))?;
    let result = fit_test_data(&dataset).map_err(map_error)?;
    print_json(&result)
}

fn import_model(target: &str) -> Result<(), CliError> {
    let imported = import_structure_file(Path::new(target)).map_err(map_error)?;
    print_json(&imported)
}

fn map_error(error: MaterialError) -> CliError {
    let code = match error {
        MaterialError::Io(_) => EXIT_RUNTIME_IO,
        _ => EXIT_INVALID_INPUT,
    };
    CliError {
        code,
        message: error.to_string(),
    }
}

fn load_record(target: &str) -> Result<MaterialRecord, CliError> {
    if let Some(record) = find_builtin(target) {
        return Ok(record);
    }
    let path = Path::new(target);
    if path.exists() {
        return MaterialRecord::from_file(path).map_err(map_error);
    }
    Err(map_error(MaterialError::NotFound(target.into())))
}

fn print_json(value: &impl Serialize) -> Result<(), CliError> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| CliError::invalid(error.to_string()))?;
    println!("{text}");
    Ok(())
}

#[derive(Serialize)]
struct MaterialSummary {
    id: String,
    name: String,
    kind: isogaze_pipeline::materials::MaterialKind,
    condition: String,
    rank: MaterialRank,
    source: String,
    license: String,
    temperature_range_k: Option<[f64; 2]>,
    thickness_range_m: Option<[f64; 2]>,
    has_plasticity_curve: bool,
    curves: Vec<String>,
}

fn list() -> Result<(), CliError> {
    let summaries: Vec<MaterialSummary> = builtin_library()
        .into_iter()
        .map(|record| {
            let temperature_range_k = record.temperature_range_k();
            let thickness_range_m = record.thickness_range_m();
            let has_plasticity_curve = record.plastic_strain_range().is_some();
            let curves = record.curves.iter().map(|c| c.name.clone()).collect();
            MaterialSummary {
                id: record.id,
                name: record.name,
                kind: record.kind,
                condition: record.default_condition,
                rank: record.rank,
                source: record.source_summary,
                license: record.license,
                temperature_range_k,
                thickness_range_m,
                has_plasticity_curve,
                curves,
            }
        })
        .collect();
    print_json(&summaries)
}

fn show(target: &str) -> Result<(), CliError> {
    let record = load_record(target)?;
    print_json(&record)
}

fn resolve(target: &str, args: &[&str]) -> Result<(), CliError> {
    let record = load_record(target)?;
    let mut conditions = MaterialOperatingConditions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--temperature-k" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| CliError::invalid(MATERIAL_USAGE))?;
                let val = raw
                    .parse::<f64>()
                    .map_err(|_| CliError::invalid(format!("invalid --temperature-k: {raw}")))?;
                conditions.operating_temperature_k = Some(val);
                i += 2;
            }
            "--thickness-m" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| CliError::invalid(MATERIAL_USAGE))?;
                let val = raw
                    .parse::<f64>()
                    .map_err(|_| CliError::invalid(format!("invalid --thickness-m: {raw}")))?;
                conditions.thickness_m = Some(val);
                i += 2;
            }
            other => {
                return Err(CliError::invalid(format!(
                    "unknown option {other}; {MATERIAL_USAGE}"
                )));
            }
        }
    }
    let resolved = resolve_material(&record, &conditions).map_err(map_error)?;
    print_json(&resolved)
}

fn parse_range(raw: &str, flag: &str) -> Result<[f64; 2], CliError> {
    let (a, b) = raw
        .split_once(',')
        .ok_or_else(|| CliError::invalid(format!("{flag} expects min,max")))?;
    let min = a
        .trim()
        .parse::<f64>()
        .map_err(|_| CliError::invalid(format!("invalid min in {flag}: {raw}")))?;
    let max = b
        .trim()
        .parse::<f64>()
        .map_err(|_| CliError::invalid(format!("invalid max in {flag}: {raw}")))?;
    Ok([min, max])
}

fn parse_rank(raw: &str) -> Result<MaterialRank, CliError> {
    match raw {
        "customer_measured" => Ok(MaterialRank::CustomerMeasured),
        "standard" => Ok(MaterialRank::Standard),
        "supplier_sheet" => Ok(MaterialRank::SupplierSheet),
        "estimate" => Ok(MaterialRank::Estimate),
        _ => Err(CliError::invalid(format!(
            "invalid --rank {raw}; expected customer_measured, standard, supplier_sheet, or estimate"
        ))),
    }
}

fn custom(args: &[&str]) -> Result<(), CliError> {
    let mut id = None;
    let mut name = None;
    let mut source = None;
    let mut condition = None;
    let mut scatter = None;
    let mut rank = None;
    let mut young = None;
    let mut poisson = None;
    let mut density = None;
    let mut yield_strength = None;
    let mut lower_bound = false;
    let mut thickness_range = None;
    let mut temp_range = None;
    let mut out_path = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i];
        if flag == "--lower-bound" {
            lower_bound = true;
            i += 1;
            continue;
        }
        let val = args
            .get(i + 1)
            .copied()
            .ok_or_else(|| CliError::invalid(format!("missing value for {flag}")))?;
        match flag {
            "--id" => id = Some(val.to_owned()),
            "--name" => name = Some(val.to_owned()),
            "--source" => source = Some(val.to_owned()),
            "--condition" => condition = Some(val.to_owned()),
            "--scatter" => scatter = Some(val.to_owned()),
            "--rank" => rank = Some(parse_rank(val)?),
            "--young-modulus-pa" => {
                young = Some(
                    val.parse::<f64>()
                        .map_err(|_| CliError::invalid(format!("invalid {flag}: {val}")))?,
                );
            }
            "--poisson-ratio" => {
                poisson = Some(
                    val.parse::<f64>()
                        .map_err(|_| CliError::invalid(format!("invalid {flag}: {val}")))?,
                );
            }
            "--density-kg-m3" => {
                density = Some(
                    val.parse::<f64>()
                        .map_err(|_| CliError::invalid(format!("invalid {flag}: {val}")))?,
                );
            }
            "--yield-strength-pa" => {
                yield_strength = Some(
                    val.parse::<f64>()
                        .map_err(|_| CliError::invalid(format!("invalid {flag}: {val}")))?,
                );
            }
            "--thickness-range-m" => thickness_range = Some(parse_range(val, flag)?),
            "--temperature-range-k" => temp_range = Some(parse_range(val, flag)?),
            "--out" => out_path = Some(val.to_owned()),
            other => {
                return Err(CliError::invalid(format!(
                    "unknown option {other}; {MATERIAL_USAGE}"
                )));
            }
        }
        i += 2;
    }

    let record = build_custom_solid_record(CustomSolidInput {
        id: id.ok_or_else(|| CliError::invalid("--id is required"))?,
        name: name.ok_or_else(|| CliError::invalid("--name is required"))?,
        source: source.ok_or_else(|| CliError::invalid("--source is required"))?,
        condition: condition.ok_or_else(|| CliError::invalid("--condition is required"))?,
        scatter: scatter.ok_or_else(|| CliError::invalid("--scatter is required"))?,
        rank: rank.ok_or_else(|| CliError::invalid("--rank is required"))?,
        young_modulus_pa: young
            .ok_or_else(|| CliError::invalid("--young-modulus-pa is required"))?,
        poisson_ratio: poisson.ok_or_else(|| CliError::invalid("--poisson-ratio is required"))?,
        density_kg_m3: density.ok_or_else(|| CliError::invalid("--density-kg-m3 is required"))?,
        yield_strength_pa: yield_strength,
        strength_is_lower_bound: lower_bound,
        thickness_range_m: thickness_range,
        temperature_range_k: temp_range
            .ok_or_else(|| CliError::invalid("--temperature-range-k is required"))?,
    })
    .map_err(map_error)?;

    let json = serde_json::to_string_pretty(&record)
        .map_err(|error| CliError::invalid(error.to_string()))?;
    if let Some(path) = out_path {
        fs::write(&path, format!("{json}\n")).map_err(|error| CliError {
            code: EXIT_RUNTIME_IO,
            message: error.to_string(),
        })?;
    }
    println!("{json}");
    Ok(())
}
