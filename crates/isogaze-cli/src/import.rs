use crate::CliError;
use isogaze_pipeline::model_import::{Deck, UnitSystem, inspect_file};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const USAGE: &str = "usage: isogaze import <deck.inp|deck.cdb|folder> [--units si|mm-n-s] [--out new-folder] [--solve]";

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let [input, options @ ..] = args else {
        return Err(CliError::invalid(USAGE));
    };
    let mut units = None;
    let mut out = None;
    let mut solve = false;
    let mut flags = options.iter();
    while let Some(flag) = flags.next() {
        match flag.as_str() {
            "--units" if units.is_none() => {
                units = Some(match flags.next().map(String::as_str) {
                    Some("si") => UnitSystem::Si,
                    Some("mm-n-s") => UnitSystem::MmNS,
                    _ => return Err(CliError::invalid(USAGE)),
                })
            }
            "--out" if out.is_none() => {
                out = Some(Path::new(
                    flags.next().ok_or_else(|| CliError::invalid(USAGE))?,
                ))
            }
            "--solve" if !solve => solve = true,
            _ => return Err(CliError::invalid(USAGE)),
        }
    }
    let path = Path::new(input);
    let io = |error: std::io::Error| CliError::invalid(error.to_string());
    if path.is_dir() {
        if out.is_some() {
            return Err(CliError::invalid(
                "Use --out for one deck. Folder runs return a JSON report.",
            ));
        }
        let mut files = Vec::new();
        let mut total_bytes = 0u64;
        for file in fs::read_dir(path).map_err(io)? {
            let file = file.map_err(io)?;
            if file
                .path()
                .extension()
                .and_then(|v| v.to_str())
                .is_some_and(|v| v.eq_ignore_ascii_case("inp") || v.eq_ignore_ascii_case("cdb"))
            {
                total_bytes =
                    total_bytes.saturating_add(file.path().symlink_metadata().map_err(io)?.len());
                if total_bytes > 200 * 1024 * 1024 {
                    return Err(CliError::invalid("Folder input exceeds 200 MiB"));
                }
                files.push(file.path());
                if files.len() > 1000 {
                    return Err(CliError::invalid("Folder limit is 1000 decks"));
                }
            }
        }
        files.sort();
        let mut rows = Vec::new();
        let mut inside = 0usize;
        let mut succeeded = 0usize;
        let mut matched = 0usize;
        let mut verified = 0usize;
        let mut keywords = 0usize;
        let mut changed = 0usize;
        let mut unsupported = 0usize;
        for file in &files {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let deck = match inspect_file(file, units) {
                Ok(deck) => deck,
                Err(error) => {
                    rows.push(json!({"file":name,"error":error.to_string(),"complete":false}));
                    continue;
                }
            };
            let eligible = deck.can_solve();
            inside += usize::from(eligible);
            keywords += deck.cards.len();
            if keywords > 500_000 {
                return Err(CliError::invalid("Folder keyword budget exceeded"));
            }
            for card in &deck.cards {
                use isogaze_pipeline::model_import::Disposition;
                match card.status {
                    Disposition::Imported => {}
                    Disposition::Changed => changed += 1,
                    Disposition::Unsupported => unsupported += 1,
                }
            }
            let outcome = if solve && eligible {
                match solve_deck(&deck) {
                    Ok(result) => {
                        succeeded += 1;
                        if result["verification_verdict"] == "pass" {
                            verified += 1;
                        }
                        compare(file, result)
                    }
                    Err(error) => json!({"error":error,"matched":false}),
                }
            } else {
                Value::Null
            };
            matched += usize::from(outcome["matched"] == true);
            let inventory=deck.cards.iter().map(|card|json!({"line":card.line,"keyword":card.keyword,"status":card.status,"effect":card.effect})).collect::<Vec<_>>();
            rows.push(json!({"file":name,"in_range":eligible,"keywords":inventory,"refusals":deck.refusals,"outcome":outcome,"complete":true}));
        }
        let accounted = rows.iter().all(|row| row["complete"] == true);
        println!(
            "{}",
            json!({"units":units,"files":files.len(),"keywords_reported":keywords,"imported":keywords-changed-unsupported,"changed":changed,"unsupported":unsupported,"inventory_complete":accounted,"in_range":inside,"solved":succeeded,"verified":verified,"matched":matched,"pass":solve && accounted && inside>0 && matched*5>=inside*4,"models":rows})
        );
        return Ok(());
    }
    let deck = inspect_file(path, units).map_err(|e| CliError::invalid(e.to_string()))?;
    if let Some(dir) = out {
        deck.export(dir)
            .map_err(|e| CliError::invalid(e.to_string()))?;
    }
    let result = if solve && deck.can_solve() {
        Some(solve_deck(&deck).map_err(CliError::invalid)?)
    } else {
        None
    };
    println!(
        "{}",
        json!({"can_solve":deck.can_solve(),"deck":deck,"solution":result})
    );
    if solve
        && result
            .as_ref()
            .is_some_and(|v| v["verification_exit_code"] == crate::EXIT_VERIFICATION_FAILED)
    {
        return Err(CliError{code:crate::EXIT_VERIFICATION_FAILED,message:"The imported model solved, but a verification check failed. Review the attached report.".into()});
    }
    if solve && !deck.can_solve() {
        return Err(CliError::invalid(deck.refusals.join(". ")));
    }
    Ok(())
}

fn solve_deck(deck: &Deck) -> Result<Value, String> {
    let staging = tempfile::tempdir().map_err(|e| e.to_string())?;
    let dir = staging.path().join("model");
    deck.export(&dir).map_err(|e| e.to_string())?;
    let output = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .arg("solve")
        .arg(dir.join("case.json"))
        .arg("--mesh")
        .arg(dir.join("mesh.import.json"))
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success()
        && output.status.code() != Some(i32::from(crate::EXIT_VERIFICATION_FAILED))
    {
        return Err(String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(2048)
            .collect());
    }
    let mut result: Value = serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    result["verification_exit_code"] = json!(output.status.code());
    if !output.status.success() {
        result["verification_warning"] = json!(
            String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(2048)
                .collect::<String>()
        );
    }
    Ok(result)
}

fn compare(file: &Path, solution: Value) -> Value {
    let path = file.with_extension("reference.json");
    let Some(reference) = fs::symlink_metadata(&path)
        .ok()
        .filter(|m| m.is_file() && m.len() <= 65536)
        .and_then(|_| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    else {
        return json!({"solution":solution,"matched":false,"reason":"No numeric test-suite reference or trusted original result was supplied."});
    };
    let matched = solution["status"] == "solved"
        && reference["outputs"].as_object().is_some_and(|outputs| {
            !outputs.is_empty()
                && solution["evidence"]["outputs"]
                    .as_object()
                    .is_some_and(|actual| actual.len() == outputs.len())
                && outputs.iter().all(|(key, value)| {
                    let Some(expected) = value.as_f64() else {
                        return false;
                    };
                    solution["evidence"]["outputs"][key]["value"]
                        .as_f64()
                        .is_some_and(|actual| {
                            (actual - expected).abs()
                                <= if expected == 0. {
                                    1e-9
                                } else {
                                    expected.abs() * 0.01
                                }
                        })
                })
        });
    let errors=reference["outputs"].as_object().into_iter().flatten().filter_map(|(name,expected)|{
        let expected=expected.as_f64()?;
        let actual=solution["evidence"]["outputs"][name]["value"].as_f64()?;
        let delta=(actual-expected).abs();
        Some(json!({"name":name,"expected":expected,"actual":actual,"absolute_difference":delta,"relative_difference":(expected!=0.).then(||delta/expected.abs())}))
    }).collect::<Vec<_>>();
    json!({"solution":solution,"reference":reference,"matched":matched,"comparison":errors})
}
