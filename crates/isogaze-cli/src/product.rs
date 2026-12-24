use crate::durability::{from_journal, from_lock};
use crate::{
    CliError, EXIT_REFUSED, EXIT_RUNTIME_IO, USAGE,
    pipeline::{at_terminal, confirm, runtime},
};
use isogaze_pipeline::{ProductEntry, ProductError, ProductStore, ProductUpdate};
use serde_json::json;
use std::{fs, path::Path};

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["show", project] => {
            let store = ProductStore::new(Path::new(project));
            let model = store.read().map_err(from_product)?;
            let claims: serde_json::Map<_, _> = store
                .claim_states()
                .map_err(from_product)?
                .into_iter()
                .map(|(id, state)| (id, json!(state)))
                .collect();
            println!(
                "{:#}",
                json!({"entries": model.entries, "claim_states": claims})
            );
            Ok(())
        }
        ["propose", project, draft] => {
            let draft = serde_json::from_slice(&fs::read(draft).map_err(runtime)?)
                .map_err(|error| CliError::invalid(format!("{draft}: {error}")))?;
            print(ProductStore::new(Path::new(project)).propose(draft, "command line"))
        }
        ["confirm", project, id, "--engineer", engineer] => {
            let store = ProductStore::new(Path::new(project));
            let entry = reviewed(&store, id, &format!("Confirm it as {engineer:?}"))?;
            print(store.confirm(&entry, engineer))
        }
        [
            "withdraw",
            project,
            id,
            "--engineer",
            engineer,
            "--reason",
            reason,
        ] => {
            let store = ProductStore::new(Path::new(project));
            let action = format!("Withdraw it as {engineer:?}, because {reason:?}");
            let entry = reviewed(&store, id, &action)?;
            print(store.withdraw(&entry, engineer, reason))
        }
        _ => Err(CliError::invalid(USAGE)),
    }
}

fn reviewed(store: &ProductStore, id: &str, action: &str) -> Result<ProductEntry, CliError> {
    if !at_terminal() {
        return Err(CliError::invalid(
            "this decision needs an engineer at an interactive terminal",
        ));
    }
    let entry = store
        .read()
        .and_then(|model| model.entry(id).cloned())
        .map_err(from_product)?;
    let shown = format!("{:#}\n{action}.\n", json!(entry));
    if confirm(&shown, &entry.digest())? {
        Ok(entry)
    } else {
        Err(CliError::cancelled("the decision was not confirmed"))
    }
}

fn print(update: Result<ProductUpdate, ProductError>) -> Result<(), CliError> {
    let update = update.map_err(from_product)?;
    println!(
        "{:#}",
        json!({"entry": update.entry, "copy_of_old_project": update.copy_of_old_project})
    );
    Ok(())
}

fn from_product(error: ProductError) -> CliError {
    let code = match error {
        ProductError::Project(error) => return CliError::from_project(error),
        ProductError::Journal(error) => return from_journal(error),
        ProductError::Locked(error) => return from_lock(error),
        ProductError::ClaimRefused(_) => EXIT_REFUSED,
        ProductError::Copy(_)
        | ProductError::Audit(_)
        | ProductError::Record(_)
        | ProductError::RecordKept(_) => EXIT_RUNTIME_IO,
        _ => return CliError::invalid(error.to_string()),
    };
    CliError {
        code,
        message: error.to_string(),
    }
}
