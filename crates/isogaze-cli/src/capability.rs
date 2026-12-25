use crate::{CliError, EXIT_VERIFICATION_FAILED, USAGE, product_budgets};
use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    CAPABILITIES, CASES_DIRECTORY, CaseEngine, Docker, EVIDENCE_FILE, EngineDigest,
    RegisteredCapability, ResultStanding, capability_folder, read_present_evidence,
    record_evidence, registry, run_capability,
};
use isogaze_verify::{CaseEvidence, CaseOutcome};
use serde_json::json;
use std::path::{Path, PathBuf};

const HELP: &str = "usage: isogaze capability list [--cases <folder>]
       isogaze capability show <id>
       isogaze capability check <id> [options]
       isogaze capability compare <id> <case> <aster-digest>

options of check:
  --cases <folder>          the folder <id> with its cases, or the folder that holds it
                            (default: fixtures/capabilities)
  --case <name>             run one case
  --engine-sha256 <digest>  use an engine from the local store
  --wall-time <seconds>     the limit of each solve (default: 120)
  --record <file>           where the evidence is written
                            (default: evidence.json beside the cases)";

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["list"] => print(&json!({"capabilities": registry()})),
        ["list", "--cases", cases] => {
            let standings = CAPABILITIES
                .iter()
                .map(|capability| {
                    read_present_evidence(Path::new(cases), capability.id)
                        .map(|evidence| capability.standing(&evidence))
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(CliError::from_case)?;
            print(&json!({"capabilities": standings}))
        }
        ["show", id] => {
            let capability = RegisteredCapability::find(id).map_err(CliError::from_case)?;
            let evidence = capability.evidence();
            print(&json!({
                "capability": capability.standing(evidence),
                "cases": evidence.cases.iter().map(view).collect::<Vec<_>>(),
            }))
        }
        ["--help"] | ["check", "--help"] | ["check", _, "--help"] => {
            println!("{HELP}");
            Ok(())
        }
        ["compare", id, name, digest] => compare(id, name, digest),
        ["check", id, ref options @ ..] => check(id, options),
        _ => Err(CliError::invalid(USAGE)),
    }
}

fn view(case: &CaseEvidence) -> serde_json::Value {
    let mut view = json!(case);
    view["passed"] = case.passed().into();
    view
}

fn print(value: &serde_json::Value) -> Result<(), CliError> {
    println!("{value:#}");
    Ok(())
}

fn check(id: &str, options: &[&str]) -> Result<(), CliError> {
    let capability = RegisteredCapability::find(id).map_err(CliError::from_case)?;
    let (mut cases, mut record, mut only, mut wall_time) = (None, None, None, None);
    let mut stored = None;
    for option in options.chunks(2) {
        match option {
            ["--cases", path] if cases.is_none() => cases = Some(PathBuf::from(path)),
            ["--record", path] if record.is_none() => record = Some(PathBuf::from(path)),
            ["--case", name] if only.is_none() => only = Some(*name),
            ["--engine-sha256", digest] if stored.is_none() => {
                stored = Some(EngineDigest::new((*digest).into()).map_err(CliError::from_case)?);
            }
            ["--wall-time", seconds] if wall_time.is_none() => {
                wall_time = Some(crate::parse_wall_time(seconds)?);
            }
            _ => return Err(CliError::invalid(USAGE)),
        }
    }
    let cases = cases.unwrap_or_else(|| PathBuf::from(CASES_DIRECTORY));
    let folder = capability_folder(&cases, id).map_err(CliError::from_case)?;
    let record = record.unwrap_or_else(|| folder.join(EVIDENCE_FILE));
    if let Some(missing) = record
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty() && !parent.is_dir())
    {
        return Err(CliError::invalid(format!(
            "the evidence cannot be written, because there is no folder {}",
            missing.display()
        )));
    }
    let docker = match Docker::local() {
        Err(_) if stored.is_some() => None,
        docker => Some(docker.map_err(CliError::from_case)?),
    };
    let engine = CaseEngine {
        docker: docker.as_ref(),
        stored: stored.as_ref(),
    };
    let installed = engine
        .solver(capability.solver)
        .map_err(CliError::from_case)?;
    let _lease = product_budgets()?
        .reserve(
            installed
                .capability_grant()
                .limits(wall_time.unwrap_or_default())
                .resources(2),
            "capability cases",
        )
        .map_err(CliError::from_admission)?;
    let run = run_capability(
        capability,
        &cases,
        only,
        wall_time.unwrap_or_default(),
        engine,
        &CancellationToken::default(),
        |case| {
            eprintln!(
                "{} {}",
                if case.passed() { "pass" } else { "FAIL" },
                case.name
            )
        },
    )
    .map_err(CliError::from_case)?;
    let evidence = record_evidence(&record, id, &run).map_err(CliError::from_case)?;
    print(&json!({
        "recorded": record,
        "capability": capability.standing_with(&evidence, run.engine.clone()),
        "cases": run.cases.iter().map(view).collect::<Vec<_>>(),
    }))?;
    let failed = run.cases.iter().filter(|case| !case.passed()).count();
    if failed > 0 {
        return Err(CliError {
            code: EXIT_VERIFICATION_FAILED,
            message: format!("{failed} of {} cases failed", run.cases.len()),
        });
    }
    Ok(())
}

pub(crate) fn state_level(standing: &ResultStanding) {
    let about = standing.capability.as_deref().unwrap_or("this result");
    if standing.reasons.is_empty() {
        eprintln!("{}: {about}", standing.level_text);
    } else {
        eprintln!(
            "{}: {about}. {}",
            standing.level_text,
            standing.reasons.join("; ")
        );
    }
}

fn compare(id: &str, name: &str, digest: &str) -> Result<(), CliError> {
    let capability = RegisteredCapability::find(id).map_err(CliError::from_case)?;
    if capability.solver != isogaze_pipeline::Solver::Calculix {
        return Err(CliError::invalid(
            "Choose a CalculiX solid case for comparison.",
        ));
    }
    let digest = EngineDigest::new(digest.into()).map_err(CliError::from_case)?;
    let engine = CaseEngine {
        docker: None,
        stored: Some(&digest),
    }
    .solver(capability.solver)
    .map_err(CliError::from_case)?;
    if engine != isogaze_pipeline::Solver::CodeAster {
        return Err(CliError::invalid(
            "Choose the receipt digest of a Code_Aster installation.",
        ));
    }
    let _lease = product_budgets()?
        .reserve(
            engine
                .capability_grant()
                .limits(Default::default())
                .resources(2),
            "solver comparison",
        )
        .map_err(CliError::from_admission)?;
    let docker = Docker::local().map_err(CliError::from_case)?;
    let run = |stored| {
        run_capability(
            capability,
            Path::new(CASES_DIRECTORY),
            Some(name),
            Default::default(),
            CaseEngine {
                docker: Some(&docker),
                stored,
            },
            &CancellationToken::default(),
            |_| {},
        )
        .map_err(CliError::from_case)
    };
    let second = run(Some(&digest))?;
    let first = run(None)?;
    let a = &first.cases[0];
    let b = &second.cases[0];
    let (
        CaseOutcome::Reference {
            comparisons: left, ..
        },
        CaseOutcome::Reference {
            comparisons: right, ..
        },
    ) = (&a.outcome, &b.outcome)
    else {
        print(&json!({"calculix":view(a),"code_aster":view(b),"verdict":"incomplete"}))?;
        return Err(CliError::invalid(
            "Both engines must finish the same reference case.",
        ));
    };
    if a.case_sha256 != b.case_sha256 || left.is_empty() || left.len() != right.len() {
        return Err(CliError::invalid(
            "The cases or outputs changed between runs. Run the comparison again.",
        ));
    }
    let mut passed = a.passed() && b.passed();
    let mut rows = Vec::new();
    for (x, y) in left.iter().zip(right) {
        if x.reference != y.reference
            || x.measure
                .as_ref()
                .zip(y.measure.as_ref())
                .is_some_and(|(a, b)| a != b)
        {
            return Err(CliError::invalid(
                "The reference quantities differ between engines.",
            ));
        }
        let difference = x.measured.zip(y.measured).map(|(u, v)| (u - v).abs());
        let tolerance = x.reference.value.abs() * x.reference.relative_tolerance;
        let agrees = difference.is_some_and(|delta| delta.is_finite() && delta <= tolerance);
        passed &= agrees;
        rows.push(json!({
            "quantity":x.reference.quantity,
            "unit":x.reference.unit,
            "reference":x.reference.value,
            "calculix":x.measured,
            "code_aster":y.measured,
            "absolute_difference":difference,
            "allowed_difference":tolerance,
            "agrees":agrees
        }));
    }
    print(&json!({
        "case":name,
        "sha256":a.case_sha256,
        "engines":[first.engine,second.engine],
        "outputs":rows,
        "passed":passed,
        "calculix_checks":a.passed(),
        "code_aster_checks":b.passed(),
        "calculix_case":view(a),
        "code_aster_case":view(b),
    }))?;
    if !passed {
        return Err(CliError {
            code: EXIT_VERIFICATION_FAILED,
            message: "Check the two routes against the reference and inspect their force balance."
                .into(),
        });
    }
    Ok(())
}
