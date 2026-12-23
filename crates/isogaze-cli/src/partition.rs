use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use isogaze_core::{
    Association, CellBlock, Dataset,
    execution::{estimate_graph_peak_bytes, execute_graph_admitted},
    filters::SavedFilter,
    formats::{Format, INPUT_LIMIT, read_mesh_bytes, write_dataset},
    graph::{CancellationToken, NodeId, Operation},
    operators::extract_surface,
    partition::{join, owned_vtk_cells, surface_integral, vtk_global_ids},
    resources::Resources,
    sidecar::read_regular,
    vtk_stream::FieldStats,
};
use isogaze_render::{
    Camera, ColorMap, Framebuffer, RenderQuality, RenderSnapshot, VectorDisplay, ViewStyle,
    render_view,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;

use crate::{CliError, product_budgets, script};

const MAX_PLAN: u64 = 256 * 1024;
const MAX_MESSAGE: u64 = 20 * 1024 * 1024;
const MAX_PARTITIONS: usize = 8;
const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u32,
    partitions: Vec<Partition>,
    #[serde(default)]
    filters: Vec<SavedFilter>,
    #[serde(default)]
    global_filters: Vec<SavedFilter>,
    #[serde(default)]
    statistics: Vec<Field>,
    #[serde(default)]
    surface_integrals: Vec<Field>,
    output: Option<PathBuf>,
    picture: Option<Picture>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Partition {
    source: PathBuf,
    ssh: Option<Ssh>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ssh {
    command: Vec<String>,
    host: String,
    executable: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    name: String,
    association: Association,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Picture {
    path: PathBuf,
    width: usize,
    height: usize,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Work {
    Filter {
        source: PathBuf,
        filters: Vec<SavedFilter>,
    },
    Raster {
        vtu: String,
        width: usize,
        height: usize,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Message {
    version: u32,
    work: Work,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Reply {
    Mesh {
        vtu: String,
    },
    Pixels {
        rgb: Vec<u8>,
        depth: Vec<Option<f32>>,
    },
    Failed {
        error: String,
    },
}

fn error(error: impl std::fmt::Display) -> CliError {
    CliError::invalid(error.to_string())
}

fn read<T: DeserializeOwned>(input: impl BufRead) -> Result<T, CliError> {
    let mut bytes = Vec::new();
    input
        .take(MAX_MESSAGE + 1)
        .read_until(b'\n', &mut bytes)
        .map_err(error)?;
    if bytes.len() as u64 > MAX_MESSAGE {
        return Err(error("partition message exceeds the protocol limit"));
    }
    serde_json::from_slice(&bytes).map_err(error)
}

fn write(output: &mut impl Write, value: &impl Serialize) -> Result<(), CliError> {
    let bytes = serde_json::to_vec(value).map_err(error)?;
    if bytes.len() as u64 >= MAX_MESSAGE {
        return Err(error("partition message exceeds the protocol limit"));
    }
    output.write_all(&bytes).map_err(error)?;
    output.write_all(b"\n").map_err(error)?;
    output.flush().map_err(error)
}

fn vtu(data: &Dataset) -> Result<String, CliError> {
    let temporary = tempfile::tempdir().map_err(error)?;
    let path = temporary.path().join("data.vtu");
    write_dataset(&path, Format::Vtu, data).map_err(error)?;
    let bytes = read_regular(&path, INPUT_LIMIT as u64)
        .map_err(error)?
        .ok_or_else(|| error("worker data was not written"))?;
    String::from_utf8(bytes).map_err(error)
}

fn dims(width: usize, height: usize) -> Result<(), CliError> {
    if !(1..=512).contains(&width) || !(1..=512).contains(&height) {
        return Err(error("partition picture dimensions must be 1 to 512"));
    }
    Ok(())
}

fn raster(work: Dataset, width: usize, height: usize) -> Result<Reply, CliError> {
    dims(width, height)?;
    let snapshot = RenderSnapshot::build(
        Arc::new(work),
        None,
        1,
        RenderQuality::Exact,
        None,
        VectorDisplay::Magnitude,
        ColorMap::default(),
        false,
    );
    let mut camera = Camera::default();
    camera.reset_to_bounds(snapshot.radius);
    let mut frame = Framebuffer::new(width, height);
    render_view(&snapshot, &camera, &ViewStyle::default(), &mut frame);
    Ok(Reply::Pixels {
        rgb: frame.rgb,
        depth: frame
            .depth
            .into_iter()
            .map(|depth| depth.is_finite().then_some(depth))
            .collect(),
    })
}

fn apply(dataset: Arc<Dataset>, filters: Vec<SavedFilter>) -> Result<Arc<Dataset>, CliError> {
    let last = filters.last().map_or(1, |filter| filter.id);
    let graph = script::graph(&dataset, filters)?;
    let budgets = product_budgets()?;
    let estimate = estimate_graph_peak_bytes(&graph, &dataset);
    let execution = execute_graph_admitted(
        &graph,
        dataset,
        graph.revision,
        &CancellationToken::default(),
        budgets.budget(),
        estimate,
    )
    .map_err(error)?;
    execution
        .outputs
        .get(&NodeId(last))
        .and_then(|result| result.dataset())
        .cloned()
        .ok_or_else(|| error("partition graph output must contain a dataset"))
}

fn validate_local_filters(filters: &[SavedFilter]) -> Result<(), CliError> {
    let mut previous = 1;
    for filter in filters {
        if filter.id < 7 || filter.input != previous {
            return Err(error(
                "partition-local filters must form a threshold chain starting at source node 1",
            ));
        }
        if !matches!(filter.operation, Operation::Threshold { .. }) {
            return Err(error(
                "only threshold can execute on isolated partitions, because other filters can need neighbors across boundaries; place those filters in global_filters to run on the joined mesh",
            ));
        }
        previous = filter.id;
    }
    Ok(())
}

pub(super) fn worker() -> Result<(), CliError> {
    let request: Message = read(io::stdin().lock())?;
    let response = match request.work {
        _ if request.version != VERSION => Err(error("unsupported partition protocol version")),
        Work::Filter { source, filters } if filters.len() <= 64 => (|| {
            validate_local_filters(&filters)?;
            let budgets = product_budgets()?;
            let (dataset, _admission) =
                script::open(&source, 0, &budgets, &CancellationToken::default())?;
            let owned = owned_vtk_cells(dataset.as_ref().clone(), false).map_err(error)?;
            let owned = vtk_global_ids(owned, None).map_err(error)?;
            let result = apply(Arc::new(owned), filters)?;
            Ok(Reply::Mesh { vtu: vtu(&result)? })
        })(),
        Work::Raster { vtu, width, height } => (|| {
            let budgets = product_budgets()?;
            dims(width, height)?;
            let _lease = budgets
                .reserve(
                    Resources {
                        memory: isogaze_core::formats::DECODE_RESERVATION,
                        ..Resources::default()
                    },
                    "partition raster",
                )
                .map_err(error)?;
            let data = read_mesh_bytes(vtu.as_bytes(), Format::Vtu, 1).map_err(error)?;
            raster(data, width, height)
        })(),
        _ => Err(error(
            "only threshold chains can run independently on each partition",
        )),
    };
    let reply = response.unwrap_or_else(|failure| Reply::Failed {
        error: failure.message,
    });
    write(&mut io::stdout().lock(), &reply)
}

enum WorkerFailure {
    Interrupted(CliError),
    Refused(CliError),
}

fn process(part: &Partition, work: Work) -> Result<Reply, CliError> {
    let request = Message {
        version: VERSION,
        work,
    };
    let endpoint = part.ssh.as_ref().map_or("local", |ssh| ssh.host.as_str());
    match attempt(part, &request) {
        Ok(reply) => Ok(reply),
        Err(WorkerFailure::Refused(failure)) => Err(error(format!(
            "partition {} on {endpoint} refused the request: {}",
            part.source.display(),
            failure.message
        ))),
        Err(WorkerFailure::Interrupted(first)) => match attempt(part, &request) {
            Ok(reply) => Ok(reply),
            Err(second) => {
                let failure = match second {
                    WorkerFailure::Interrupted(failure) | WorkerFailure::Refused(failure) => {
                        failure
                    }
                };
                Err(error(format!(
                    "partition {} on {endpoint} failed after one restart: {} (first attempt: {})",
                    part.source.display(),
                    failure.message,
                    first.message
                )))
            }
        },
    }
}

fn attempt(part: &Partition, request: &Message) -> Result<Reply, WorkerFailure> {
    let interrupted = |error_value: io::Error| WorkerFailure::Interrupted(error(error_value));
    let mut command = if let Some(ssh) = &part.ssh {
        let mut command = Command::new(&ssh.command[0]);
        command
            .args(&ssh.command[1..])
            .arg("--")
            .arg(&ssh.host)
            .arg(&ssh.executable);
        command
    } else {
        Command::new(std::env::current_exe().map_err(interrupted)?)
    };
    let mut child = command
        .arg("partition-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(interrupted)?;
    let outcome = (|| {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| error("worker stdin unavailable"))?;
        write(&mut stdin, request)?;
        drop(stdin);
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| error("worker stdout unavailable"))?;
        read::<Reply>(io::BufReader::new(stdout))
    })();
    if outcome.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(interrupted)?;
    match outcome {
        Ok(Reply::Failed { error: failure }) => Err(WorkerFailure::Refused(error(failure))),
        Ok(reply) if status.success() => Ok(reply),
        Ok(_) => Err(WorkerFailure::Interrupted(error(format!(
            "partition worker ended with {status}"
        )))),
        Err(problem) => Err(WorkerFailure::Interrupted(error(format!(
            "partition worker ended with {status}: {}",
            problem.message
        )))),
    }
}

fn parallel<T: Send>(
    parts: &[Partition],
    task: impl Fn(&Partition, usize) -> Result<T, CliError> + Sync,
) -> Result<Vec<T>, CliError> {
    let mut results = Vec::with_capacity(parts.len());
    for (batch, pair) in parts.chunks(2).enumerate() {
        std::thread::scope(|scope| {
            let task = &task;
            let handles: Vec<_> = pair
                .iter()
                .enumerate()
                .map(|(offset, part)| scope.spawn(move || task(part, batch * 2 + offset)))
                .collect();
            for handle in handles {
                results.push(
                    handle
                        .join()
                        .map_err(|_| error("partition worker task panicked"))??,
                );
            }
            Ok(())
        })?;
    }
    Ok(results)
}

fn surface_piece(surface: &Dataset, start: usize, end: usize) -> Result<Dataset, CliError> {
    let begin = start
        .checked_sub(1)
        .map_or(0, |index| surface.cells.offsets[index]);
    let stop = end
        .checked_sub(1)
        .map_or(0, |index| surface.cells.offsets[index]);
    Dataset::new(
        1,
        surface.points.to_vec(),
        CellBlock {
            types: surface.cells.types[start..end].into(),
            offsets: surface.cells.offsets[start..end]
                .iter()
                .map(|offset| offset - begin)
                .collect(),
            connectivity: surface.cells.connectivity[begin as usize..stop as usize].into(),
        },
        vec![],
    )
    .map_err(error)
}

fn picture(data: &Dataset, spec: &Picture, partitions: &[Partition]) -> Result<Vec<u8>, CliError> {
    dims(spec.width, spec.height)?;
    let (_, surface) = extract_surface(data).map_err(error)?;
    if surface
        .cells
        .types
        .iter()
        .any(|kind| !matches!(kind, 5 | 9))
    {
        return Err(error(
            "partition pictures support opaque triangles and quadrilaterals",
        ));
    }
    let count = surface.cells.types.len();
    let frames = parallel(partitions, |part, index| {
        let start = count * index / partitions.len();
        let end = count * (index + 1) / partitions.len();
        if start == end {
            return Ok(Reply::Pixels {
                rgb: ViewStyle::default().background[..3].repeat(spec.width * spec.height),
                depth: vec![None; spec.width * spec.height],
            });
        }
        let piece = surface_piece(&surface, start, end)?;
        process(
            part,
            Work::Raster {
                vtu: vtu(&piece)?,
                width: spec.width,
                height: spec.height,
            },
        )
    })?;
    let pixels = spec.width * spec.height;
    let mut depth = vec![f32::INFINITY; pixels];
    let background = ViewStyle::default().background;
    let mut rgb = background[..3].repeat(pixels);
    for frame in frames {
        let Reply::Pixels {
            rgb: source,
            depth: candidates,
        } = frame
        else {
            return Err(error("partition worker returned a non-picture reply"));
        };
        if source.len() != rgb.len() || candidates.len() != pixels {
            return Err(error("partition picture dimensions disagree"));
        }
        for (point, candidate) in candidates.into_iter().enumerate() {
            if let Some(candidate) = candidate
                && candidate.is_finite()
                && candidate < depth[point]
            {
                depth[point] = candidate;
                rgb[point * 3..point * 3 + 3].copy_from_slice(&source[point * 3..point * 3 + 3]);
            }
        }
    }
    Ok(rgb)
}

fn safe_ssh(ssh: &Ssh) -> bool {
    let token = |value: &str, allowed: &[u8]| {
        !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || allowed.contains(&byte))
    };
    !ssh.command.is_empty()
        && !ssh.command[0].is_empty()
        && !ssh.host.starts_with('-')
        && token(&ssh.host, b"@._-:")
        && !ssh.executable.starts_with('-')
        && token(&ssh.executable, b"/._-")
}

pub(super) fn run(path: &Path) -> Result<(), CliError> {
    let bytes = read_regular(path, MAX_PLAN)
        .map_err(error)?
        .ok_or_else(|| error("partition plan is missing"))?;
    let plan: Plan = serde_json::from_slice(&bytes).map_err(error)?;
    if plan.version != VERSION
        || plan.partitions.is_empty()
        || plan.partitions.len() > MAX_PARTITIONS
        || plan.filters.len() > 64
        || plan.global_filters.len() > 64
        || plan
            .partitions
            .iter()
            .any(|part| part.ssh.as_ref().is_some_and(|ssh| !safe_ssh(ssh)))
    {
        return Err(error(
            "invalid partition plan, launch configuration or local filter chain",
        ));
    }
    validate_local_filters(&plan.filters)?;
    let budgets = product_budgets()?;
    let _lease = budgets
        .reserve(
            Resources {
                memory: isogaze_core::formats::DECODE_RESERVATION * 2
                    + (64 * 1024 * 1024) * plan.partitions.len() as u64,
                ..Resources::default()
            },
            "partitioned execution",
        )
        .map_err(error)?;
    let parts = parallel(&plan.partitions, |part, _| {
        let source = if part.ssh.is_some() {
            part.source.clone()
        } else {
            part.source.canonicalize().map_err(error)?
        };
        let reply = process(
            part,
            Work::Filter {
                source,
                filters: plan.filters.clone(),
            },
        )?;
        let Reply::Mesh { vtu } = reply else {
            return Err(error("partition worker returned a non-mesh reply"));
        };
        read_mesh_bytes(vtu.as_bytes(), Format::Vtu, 1).map_err(error)
    })?;
    let joined = join(&parts, 1).map_err(error)?;
    drop(parts);
    let result = apply(Arc::new(joined), plan.global_filters)?;
    let statistics = plan.statistics.iter().map(|field| {
        let values = &result.field(field.association, &field.name).ok_or_else(|| error(format!("missing field {}", field.name)))?.values;
        let stats = FieldStats::from_buffer(values, &CancellationToken::default()).map_err(error)?;
        Ok(json!({"name": field.name, "association": field.association, "count": stats.count,
            "non_finite": stats.non_finite, "min": stats.min, "max": stats.max, "sum": stats.sum, "mean": stats.mean()}))
    }).collect::<Result<Vec<_>, CliError>>()?;
    let integrals = plan
        .surface_integrals
        .iter()
        .map(|field| {
            let value = surface_integral(&result, field.association, &field.name)
                .ok_or_else(|| error(format!("cannot integrate surface field {}", field.name)))?;
            Ok(json!({"name": field.name, "association": field.association, "value": value}))
        })
        .collect::<Result<Vec<_>, CliError>>()?;
    let picture = plan
        .picture
        .as_ref()
        .map(|spec| picture(&result, spec, &plan.partitions))
        .transpose()?;
    if let Some(output) = plan.output {
        let format =
            Format::detect(&output).ok_or_else(|| error("unknown partition result format"))?;
        write_dataset(&output, format, &result).map_err(error)?;
    }
    if let (Some(spec), Some(rgb)) = (plan.picture, picture) {
        script::write_picture(
            &spec.path,
            &rgb,
            spec.width as u32,
            spec.height as u32,
            &result,
            Path::new(""),
            1,
        )?;
    }
    println!(
        "{}",
        json!({"points": result.points.len(), "cells": result.cells.types.len(), "statistics": statistics, "surface_integrals": integrals})
    );
    Ok(())
}
