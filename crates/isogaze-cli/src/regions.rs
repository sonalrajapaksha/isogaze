use crate::{
    CliError, USAGE,
    pipeline::{at_terminal, confirm, runtime},
};
use isogaze_core::{graph::CancellationToken, project::sha256_bytes};
use isogaze_pipeline::{
    ContactReport, ContactSearch, Docker, FaceId, FaceOrigins, FluidRequest, GeometryDocument,
    Region, RegionDocument, SolveError, SolveLimits, contact_states, found_contacts, read_origins,
    region_views,
};
use serde::Serialize;
use serde_json::json;
use std::{collections::BTreeMap, env, fs, io::Write, path::Path};

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let [action, args @ ..] = args else {
        return Err(CliError::invalid(USAGE));
    };
    match action.as_str() {
        "record" => record(&Arguments::parse(args, &["--out", "--origins"])?),
        "check" => check(&Arguments::parse(args, &["--origins"])?),
        "assign" => assign(&Arguments::parse(
            args,
            &["--region", "--origins", "--engineer", "--reason", "--out"],
        )?),
        "contacts" => contacts(&Arguments::parse(args, &["--cad", "--reach"])?),
        "show" => show(&Arguments::parse(args, &[])?),
        "draft-contacts" => draft_contacts(&Arguments::parse(
            args,
            &["--friction", "--contacts", "--model"],
        )?),
        "propose-contacts" => propose_contacts(&Arguments::parse(args, &["--reach"])?),
        "fluid" => fluid(&Arguments::parse(args, &["--cad", "--request", "--out"])?),
        _ => Err(CliError::invalid(USAGE)),
    }
}

pub(crate) struct Arguments<'a> {
    files: Vec<&'a Path>,
    options: Vec<(&'a str, &'a str)>,
}

impl<'a> Arguments<'a> {
    pub(crate) fn parse(args: &'a [String], known: &[&str]) -> Result<Self, CliError> {
        let mut parsed = Self {
            files: Vec::new(),
            options: Vec::new(),
        };
        let mut rest = args.iter();
        while let Some(argument) = rest.next() {
            if argument.starts_with("--") {
                let value = rest.next().filter(|_| known.contains(&argument.as_str()));
                let value = value.ok_or_else(|| CliError::invalid(USAGE))?;
                parsed.options.push((argument, value));
            } else {
                parsed.files.push(Path::new(argument));
            }
        }
        Ok(parsed)
    }

    pub(crate) fn files<const COUNT: usize>(&self) -> Result<[&'a Path; COUNT], CliError> {
        self.files
            .as_slice()
            .try_into()
            .map_err(|_| CliError::invalid(USAGE))
    }

    pub(crate) fn option(&self, name: &str) -> Option<&'a str> {
        self.options
            .iter()
            .find(|(option, _)| *option == name)
            .map(|(_, value)| *value)
    }

    pub(crate) fn required(&self, name: &str) -> Result<&'a str, CliError> {
        self.option(name).ok_or_else(|| CliError::invalid(USAGE))
    }

    fn origins(&self) -> Result<FaceOrigins, CliError> {
        self.option("--origins").map_or_else(
            || Ok(FaceOrigins::new()),
            |path| read_origins(Path::new(path)).map_err(CliError::from_case),
        )
    }
}

fn geometry(path: &Path) -> Result<GeometryDocument, CliError> {
    GeometryDocument::read(path).map_err(CliError::from_case)
}

pub(crate) fn print(value: &impl Serialize) {
    println!("{:#}", json!(value));
}

pub(crate) fn write_new(path: impl AsRef<Path>, value: &impl Serialize) -> Result<(), CliError> {
    let path = path.as_ref();
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(runtime)?;
    file.write_all(format!("{:#}\n", json!(value)).as_bytes())
        .and_then(|()| file.as_file().sync_all())
        .map_err(runtime)?;
    file.persist_noclobber(path)
        .map_err(|error| runtime(error.error))?;
    Ok(())
}

fn record(arguments: &Arguments) -> Result<(), CliError> {
    let [shape, names] = arguments.files()?;
    let names: BTreeMap<String, Vec<FaceId>> =
        serde_json::from_slice(&fs::read(names).map_err(runtime)?)
            .map_err(|error| CliError::invalid(format!("{}: {error}", names.display())))?;
    let regions = names
        .into_iter()
        .map(|(name, faces)| Region { name, faces })
        .collect();
    let document = RegionDocument::record(geometry(shape)?, arguments.origins()?, regions)
        .map_err(CliError::from_case)?;
    write_new(arguments.required("--out")?, &document)?;
    print(&document.regions);
    Ok(())
}

fn check(arguments: &Arguments) -> Result<(), CliError> {
    let [record, shape] = arguments.files()?;
    let report = RegionDocument::read(record)
        .map_err(CliError::from_case)?
        .match_with(&geometry(shape)?, &arguments.origins()?);
    print(&report);
    report.accepted().map(|_| ()).map_err(CliError::from_case)
}

fn assign(arguments: &Arguments) -> Result<(), CliError> {
    let [record, shape] = arguments.files()?;
    let engineer = arguments.required("--engineer")?;
    let reason = arguments.required("--reason")?;
    let mut assigned = BTreeMap::new();
    for (_, text) in arguments
        .options
        .iter()
        .filter(|(name, _)| *name == "--region")
    {
        let (name, faces) = text
            .split_once('=')
            .ok_or_else(|| CliError::invalid("--region needs name=face,face"))?;
        assigned.insert(
            name.to_owned(),
            faces.split(',').map(|face| FaceId(face.into())).collect(),
        );
    }
    if assigned.is_empty() {
        return Err(CliError::invalid("choose at least one --region name=face"));
    }
    if !at_terminal() {
        return Err(CliError::invalid(
            "a region assignment needs an engineer at an interactive terminal",
        ));
    }
    let next = RegionDocument::read(record)
        .map_err(CliError::from_case)?
        .reassign(
            geometry(shape)?,
            arguments.origins()?,
            &assigned,
            engineer,
            reason,
        )
        .map_err(CliError::from_case)?;
    let shown = format!(
        "{:#}\nAssign these regions as {engineer:?}, because {reason:?}.\n",
        json!(next.regions)
    );
    if !confirm(&shown, &sha256_bytes(shown.as_bytes()))? {
        return Err(CliError::cancelled("no region was assigned"));
    }
    write_new(arguments.required("--out")?, &next)?;
    print(&next.regions);
    Ok(())
}

fn contacts(arguments: &Arguments) -> Result<(), CliError> {
    let [shape] = arguments.files()?;
    let search = search(arguments)?;
    let report = docker()?
        .find_contacts(
            Path::new(arguments.required("--cad")?),
            &geometry(shape)?,
            search,
            &env::temp_dir(),
            SolveLimits::DEFAULT,
            &CancellationToken::default(),
        )
        .map_err(CliError::from_case)?;
    print(&report);
    Ok(())
}

fn search(arguments: &Arguments) -> Result<ContactSearch, CliError> {
    let mut search = ContactSearch::default();
    if let Some(reach) = arguments.option("--reach") {
        search.reach_m = reach
            .parse()
            .map_err(|_| CliError::invalid("--reach needs a length in metres"))?;
    }
    Ok(search)
}

fn show(arguments: &Arguments) -> Result<(), CliError> {
    let [project] = arguments.files()?;
    print(&json!({
        "regions": region_views(project).map_err(CliError::from_case)?,
        "contacts": contact_states(project).map_err(CliError::from_case)?,
    }));
    Ok(())
}

fn propose_contacts(arguments: &Arguments) -> Result<(), CliError> {
    let [project] = arguments.files()?;
    let project = project.canonicalize().map_err(runtime)?;
    let proposed = docker()?
        .propose_contacts(
            &project,
            search(arguments)?,
            &[],
            "command line",
            SolveLimits::DEFAULT,
            &CancellationToken::default(),
        )
        .map_err(CliError::from_case)?;
    print(
        &proposed
            .iter()
            .map(|update| &update.entry)
            .collect::<Vec<_>>(),
    );
    Ok(())
}

fn draft_contacts(arguments: &Arguments) -> Result<(), CliError> {
    let [source] = arguments.files()?;
    let friction = arguments
        .option("--friction")
        .map(|text| {
            text.parse()
                .map_err(|_| CliError::invalid("--friction needs a number"))
        })
        .transpose()?;
    let model = arguments
        .option("--model")
        .map(|text| serde_json::from_value(json!(text)))
        .transpose()
        .map_err(|_| CliError::invalid("--model is bonded or contact"))?;
    let draft = match (arguments.option("--contacts"), model) {
        (Some(path), model) => {
            let report: ContactReport =
                serde_json::from_slice(&std::fs::read(path).map_err(runtime)?)
                    .map_err(|error| CliError::invalid(format!("{path}: {error}")))?;
            isogaze_pipeline::draft_contacts(
                &geometry(source)?,
                &found_contacts(&report, model),
                friction,
            )
            .map_err(|error| CliError::invalid(error.to_string()))?
        }
        (None, Some(_)) => {
            return Err(CliError::invalid(
                "--model works with --contacts. In a project, the engineer chooses the model",
            ));
        }
        (None, None) => docker()?
            .draft_contacts(
                &source.canonicalize().map_err(runtime)?,
                friction,
                &CancellationToken::default(),
            )
            .map_err(CliError::from_case)?,
    };
    print(&draft);
    Ok(())
}

fn fluid(arguments: &Arguments) -> Result<(), CliError> {
    let [shape] = arguments.files()?;
    let request = FluidRequest::read(Path::new(arguments.required("--request")?))
        .map_err(CliError::from_case)?;
    let volume = docker()?
        .extract_fluid(
            Path::new(arguments.required("--cad")?),
            &geometry(shape)?,
            &request,
            Path::new(arguments.required("--out")?),
            &env::temp_dir(),
            SolveLimits::DEFAULT,
            &CancellationToken::default(),
        )
        .map_err(CliError::from_case)?;
    print(&volume);
    Ok(())
}

pub(crate) fn docker() -> Result<Docker, CliError> {
    Docker::local().map_err(|error: SolveError| CliError::from_case(error))
}
