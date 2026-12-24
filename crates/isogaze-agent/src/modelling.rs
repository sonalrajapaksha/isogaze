use crate::PartArgs;
use isogaze_pipeline::draft::{Iteration, record};
use serde_json::{Value, json};
use std::{fs, io, path::Path};

pub fn edit(project: &Path, args: PartArgs) -> io::Result<Value> {
    if args.draft.is_empty()
        || args.draft.len() > 64
        || !args
            .draft
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(io::Error::other(
            "Use a draft name with letters, digits, underscores or hyphens.",
        ));
    }
    let mut root = project.as_os_str().to_owned();
    root.push(".drafts");
    let directory = Path::new(&root).join(args.draft);
    for path in [Path::new(&root), &directory] {
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(path)?.is_dir() => {}
            Err(error) => return Err(error),
        }
    }
    let metadata = directory.join("draft.json");
    if directory.join("stop").try_exists()? {
        return Err(io::Error::other("The engineer stopped this draft."));
    }
    if metadata.try_exists()? {
        let state: Value = serde_json::from_slice(&fs::read(metadata)?)?;
        if state["state"] != "running" {
            return Err(io::Error::other("This draft is closed."));
        }
    } else {
        let file = fs::File::create_new(metadata)?;
        serde_json::to_writer(&file, &json!({"request":args.reason,"state":"running"}))?;
        file.sync_all()?;
    }
    let part = match (args.part, args.undo) {
        (Some(part), None) => part,
        (None, Some(index)) => {
            let previous: Iteration =
                serde_json::from_slice(&fs::read(directory.join(format!("{index}.json")))?)?;
            previous.part
        }
        (None, None) => Default::default(),
        _ => {
            return Err(io::Error::other(
                "Choose either a replacement part or an earlier iteration.",
            ));
        }
    };
    let result = json!({"features":part.features.keys().collect::<Vec<_>>(),"regions":part.regions,"built":false});
    let index = record(
        &directory,
        Iteration {
            part,
            reason: args.reason,
            result: result.clone(),
            solve_ms: 0,
        },
        32,
        600_000,
    )?;
    Ok(json!({"index":index,"result":result}))
}
