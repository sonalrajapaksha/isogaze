use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use isogaze_core::{
    Association, Dataset,
    admission::{ProductBudgets, SourceAdmission},
    export::OverwritePolicy,
    flow::{FlowFrame, Seeds, TemporalFlow, TraceDirection, TraceOptions, streamlines},
    formats::{DECODE_RESERVATION, Format},
    graph::{CancellationToken, NodeId},
    publication::GraphOutputs,
    resources::Resources,
    workflow::{open_source_admitted, run_project_file_admitted},
};
use isogaze_render::{
    Camera, CameraMode, ColorMap, ColorTransfer, Lighting, LineLook, Movie, MovieFormat, Opacities,
    OpacityCurve, OutlineCache, PARTICLE_FIELD, Paint, Painter, Particles, PictureError,
    PictureRequest, RangeMode, RenderQuality, RenderSnapshot, RepresentationMode, Style,
    VectorDisplay, ViewStyle, VolumeGrid, VolumeRequest, default_field_choice, field_stats, orbit,
    write_picture,
};
use serde_json::json;

use crate::{
    CliError, EXIT_CANCELLED, EXIT_RUNTIME_IO, EXIT_UNSUPPORTED, file_formats, parse_f64_arg,
    parse_u32_arg, parse_usize_arg, product_budgets, take_value,
};

const USUAL_FRAMES: usize = 72;
const SEEDS: usize = 9;

fn picture_error(error: PictureError) -> CliError {
    let code = match error {
        PictureError::Export(error) => return CliError::from_export(error),
        PictureError::Cancelled => EXIT_CANCELLED,
        PictureError::NoFfmpeg | PictureError::Ffmpeg { .. } => EXIT_UNSUPPORTED,
        PictureError::Encoding(_) | PictureError::Frame { .. } => EXIT_RUNTIME_IO,
        _ => return CliError::invalid(error.to_string()),
    };
    CliError {
        code,
        message: error.to_string(),
    }
}

struct Loaded {
    frames: Vec<(f64, Arc<Dataset>)>,
    chosen: usize,
    outputs: Option<GraphOutputs>,
    _admission: Vec<SourceAdmission>,
}

fn load(path: &str, budgets: &ProductBudgets) -> Result<Loaded, CliError> {
    let source = Path::new(path);
    let extension = source.extension().and_then(|end| end.to_str());
    if extension.is_some_and(|end| end.eq_ignore_ascii_case("json")) {
        let (_, source, outputs, admission) =
            run_project_file_admitted(path, 1, true, &CancellationToken::default(), budgets)
                .map_err(CliError::from_workflow)?;
        let dataset = source
            .frame_dataset(outputs.frame_index)
            .ok_or_else(|| CliError::invalid("the project names a time step that is missing"))?;
        return Ok(Loaded {
            frames: vec![(outputs.physical_time.unwrap_or(0.0), dataset)],
            chosen: 0,
            outputs: Some(outputs.filters),
            _admission: vec![admission],
        });
    }
    let format =
        Format::detect(source).ok_or_else(|| CliError::invalid("unknown source extension"))?;
    if format.is_native_mesh() {
        let admission = budgets
            .admit_resources(
                Resources {
                    memory: DECODE_RESERVATION,
                    ..Resources::default()
                },
                path,
            )
            .map_err(CliError::from_admission)?;
        return Ok(Loaded {
            frames: vec![(0.0, Arc::new(file_formats::read(source, format)?))],
            chosen: 0,
            outputs: None,
            _admission: vec![admission],
        });
    }
    let (source, admission) =
        open_source_admitted(source, budgets).map_err(CliError::from_workflow)?;
    let times = source.times();
    let frames = (0..source.frame_count())
        .filter_map(|index| {
            let time = times.get(index).copied().unwrap_or(index as f64);
            Some((time, source.frame_dataset(index)?))
        })
        .collect();
    Ok(Loaded {
        frames,
        chosen: 0,
        outputs: None,
        _admission: vec![admission],
    })
}

#[derive(Default)]
enum Motion {
    #[default]
    Orbit,
    TimeSteps,
    Particles(String),
}

struct Options {
    source: String,
    out: Option<PathBuf>,
    request: PictureRequest,
    field: Option<String>,
    association: Option<Association>,
    component: VectorDisplay,
    colors: ColorTransfer,
    camera: Option<[f32; 3]>,
    is_orthographic: bool,
    opacities: Opacities,
    volume: Option<usize>,
    is_smooth: bool,
    time: Option<f64>,
    uses_processor: bool,
    overwrite: OverwritePolicy,
    motion: Option<Motion>,
    frames: Option<usize>,
    frames_per_second: u32,
}

fn choice<T: Copy>(raw: &str, flag: &str, choices: &[(&str, T)]) -> Result<T, CliError> {
    choices
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(raw))
        .map(|&(_, value)| value)
        .ok_or_else(|| {
            let names: Vec<_> = choices.iter().map(|(name, _)| *name).collect();
            CliError::invalid(format!("{flag} takes one of: {}", names.join(", ")))
        })
}

fn numbers<const N: usize>(raw: &str, flag: &str) -> Result<[f64; N], CliError> {
    let parts: Vec<f64> = raw
        .split(',')
        .map(|part| parse_f64_arg(part.trim(), flag))
        .collect::<Result<_, _>>()?;
    parts
        .try_into()
        .map_err(|_| CliError::invalid(format!("{flag} needs {N} numbers with commas between")))
}

fn share(raw: &str, flag: &str) -> Result<f32, CliError> {
    parse_f64_arg(raw, flag)
        .ok()
        .filter(|value| (0.0..=1.0).contains(value))
        .map(|value| value as f32)
        .ok_or_else(|| CliError::invalid(format!("{flag} needs a number from 0 to 1")))
}

fn background(raw: &str) -> Result<[u8; 4], CliError> {
    match raw {
        "light" => return Ok([255, 253, 248, 255]),
        "dark" => return Ok([25, 26, 23, 255]),
        "white" => return Ok([255; 4]),
        "clear" => return Ok([0; 4]),
        _ => {}
    }
    let digits = raw
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6 && digits.is_ascii())
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .ok_or_else(|| {
            CliError::invalid("--background takes light, dark, white, clear, or #rrggbb")
        })?;
    let [_, red, green, blue] = digits.to_be_bytes();
    Ok([red, green, blue, 255])
}

fn color_map(raw: &str) -> Result<ColorMap, CliError> {
    let names: Vec<(String, ColorMap)> = ColorMap::ALL
        .into_iter()
        .map(|map| (format!("{map:?}").to_lowercase(), map))
        .collect();
    let choices: Vec<_> = names.iter().map(|(name, map)| (&**name, *map)).collect();
    choice(raw, "--color-map", &choices)
}

fn size(raw: &str) -> Result<[usize; 2], CliError> {
    raw.split_once(['x', 'X'])
        .and_then(|(width, height)| Some([width.parse().ok()?, height.parse().ok()?]))
        .ok_or_else(|| CliError::invalid("--size needs a width and a height, such as 1920x1080"))
}

fn node_opacity(raw: &str) -> Result<(NodeId, f32), CliError> {
    let (node, value) = raw
        .split_once('=')
        .ok_or_else(|| CliError::invalid("--node-opacity needs <id>=<0..1>"))?;
    let node = node
        .parse()
        .map_err(|_| CliError::invalid("--node-opacity needs the number of a filter"))?;
    Ok((NodeId(node), share(value, "--node-opacity")?))
}

impl Options {
    fn parse(args: &[String], is_movie: bool) -> Result<Self, CliError> {
        let mut options = Self {
            source: args[0].clone(),
            out: None,
            request: PictureRequest {
                size: if is_movie { [960, 720] } else { [1920, 1080] },
                samples: if is_movie { 4 } else { 16 },
                style: ViewStyle {
                    background: background("light")?,
                    ..ViewStyle::default()
                },
                ..PictureRequest::default()
            },
            field: None,
            association: None,
            component: VectorDisplay::Magnitude,
            colors: ColorTransfer::default(),
            camera: None,
            is_orthographic: false,
            opacities: Opacities::default(),
            volume: None,
            is_smooth: false,
            time: None,
            uses_processor: false,
            overwrite: OverwritePolicy::FailIfExists,
            motion: None,
            frames: None,
            frames_per_second: 24,
        };
        let mut samples = None;
        let mut i = 1;
        while i < args.len() {
            let flag = args[i].as_str();
            let mut value = || take_value(args, &mut i, flag);
            let style = &mut options.request.style;
            match flag {
                "--out" => options.out = Some(PathBuf::from(value()?)),
                "--size" => options.request.size = size(value()?)?,
                "--field" => options.field = Some(value()?.to_owned()),
                "--association" => {
                    options.association = Some(choice(
                        value()?,
                        flag,
                        &[("point", Association::Point), ("cell", Association::Cell)],
                    )?);
                }
                "--component" => {
                    options.component = choice(
                        value()?,
                        flag,
                        &[
                            ("magnitude", VectorDisplay::Magnitude),
                            ("x", VectorDisplay::X),
                            ("y", VectorDisplay::Y),
                            ("z", VectorDisplay::Z),
                        ],
                    )?;
                }
                "--color-map" => options.colors.preset = color_map(value()?)?,
                "--range" => {
                    options.colors.custom_range = numbers(value()?, flag)?;
                    options.colors.range_mode = RangeMode::Custom;
                }
                "--background" => style.background = background(value()?)?,
                "--show" => {
                    style.representation = choice(
                        value()?,
                        flag,
                        &[
                            ("surface", RepresentationMode::Surface),
                            ("edges", RepresentationMode::SurfaceWithEdges),
                            ("wireframe", RepresentationMode::Wireframe),
                            ("points", RepresentationMode::Points),
                        ],
                    )?;
                }
                "--camera" => {
                    options.camera =
                        Some(numbers::<3>(value()?, flag)?.map(|number| number as f32));
                }
                "--orthographic" => options.is_orthographic = true,
                "--opacity" => options.opacities.source = share(value()?, flag)?,
                "--node-opacity" => {
                    let (node, opacity) = node_opacity(value()?)?;
                    options.opacities.nodes.insert(node, opacity);
                }
                "--volume" => options.volume = Some(parse_usize_arg(value()?, flag)?),
                "--smooth" => options.is_smooth = true,
                "--occlusion" => style.lighting.occlusion = true,
                "--shadows" => style.lighting.shadows = true,
                "--traced" => {
                    options.request.is_traced = true;
                    style.lighting = Lighting {
                        occlusion: true,
                        shadows: true,
                    };
                }
                "--samples" => samples = Some(parse_u32_arg(value()?, flag)?),
                "--time" => options.time = Some(parse_f64_arg(value()?, flag)?),
                "--no-legend" => options.request.shows_legend = false,
                "--no-axes" => options.request.shows_axes = false,
                "--processor" => options.uses_processor = true,
                "--overwrite" => options.overwrite = OverwritePolicy::Overwrite,
                "--orbit" if is_movie => options.motion = Some(Motion::Orbit),
                "--time-steps" if is_movie => options.motion = Some(Motion::TimeSteps),
                "--particles" if is_movie => {
                    options.motion = Some(Motion::Particles(value()?.to_owned()));
                }
                "--frames" if is_movie => {
                    options.frames = Some(parse_usize_arg(value()?, flag)?);
                }
                "--fps" if is_movie => options.frames_per_second = parse_u32_arg(value()?, flag)?,
                _ => return Err(CliError::invalid(format!("unknown flag '{flag}'"))),
            }
            i += 1;
        }
        if let Some(samples) = samples {
            options.request.samples = samples;
        } else if options.request.is_traced {
            options.request.samples = 64;
        }
        options.request.check().map_err(picture_error)?;
        Ok(options)
    }

    fn out(&self) -> Result<&Path, CliError> {
        self.out
            .as_deref()
            .ok_or_else(|| CliError::invalid("--out needs the file or folder to write"))
    }

    fn painter(&self) -> Painter {
        if self.uses_processor {
            Painter::with_processor()
        } else {
            Painter::new()
        }
    }

    fn shown_field(&self, dataset: &Dataset) -> Result<Option<(Association, String)>, CliError> {
        let Some(name) = &self.field else {
            return Ok(default_field_choice(dataset));
        };
        if name == "none" {
            return Ok(None);
        }
        let found = dataset.fields.iter().find(|field| {
            field.name == *name
                && self
                    .association
                    .is_none_or(|kind| kind == field.association)
        });
        found
            .map(|field| Some((field.association, field.name.clone())))
            .ok_or_else(|| CliError::invalid(format!("the dataset has no field named '{name}'")))
    }

    fn snapshot(
        &self,
        dataset: &Arc<Dataset>,
        outputs: Option<&GraphOutputs>,
        colors: &ColorTransfer,
        budgets: &ProductBudgets,
    ) -> Result<Arc<RenderSnapshot>, CliError> {
        let shown = self.shown_field(dataset)?;
        let mut snapshot = RenderSnapshot::build(
            Arc::clone(dataset),
            outputs,
            1,
            RenderQuality::Exact,
            shown.clone(),
            self.component,
            colors.clone(),
            false,
        );
        if shown.is_none() {
            snapshot = snapshot.without_field();
        }
        let mut opacities = self.opacities.clone();
        if self.volume.is_some() && opacities.source == 1.0 {
            opacities.source = 0.0;
        }
        let hides_model = opacities.source == 0.0;
        snapshot = snapshot.with_opacities(opacities);
        let mut outlines = OutlineCache::default();
        if let Some(outputs) = outputs {
            snapshot = snapshot
                .cut_open(outputs)
                .show_contours(outputs, &mut outlines)
                .show_streamlines(outputs, &mut outlines, false)
                .with_filter_outputs(outputs);
        }
        if hides_model {
            snapshot = snapshot.with_model_outline(&mut outlines);
        }
        if let Some(samples) = self.volume {
            let (association, name) =
                shown.ok_or_else(|| CliError::invalid("--volume needs a field to show"))?;
            let request = VolumeRequest {
                association,
                name,
                display: self.component,
                samples,
            };
            let _held = budgets
                .reserve(
                    Resources {
                        memory: request.most_bytes(),
                        ..Resources::default()
                    },
                    "the volume",
                )
                .map_err(CliError::from_admission)?;
            let grid = VolumeGrid::resample(dataset, &request, &CancellationToken::default())
                .map_err(|error| CliError {
                    code: EXIT_UNSUPPORTED,
                    message: error.to_string(),
                })?;
            snapshot = snapshot.with_volume(Arc::new(grid), &OpacityCurve::default());
        }
        Ok(snapshot)
    }

    fn finish(&self, snapshot: Arc<RenderSnapshot>) -> Arc<RenderSnapshot> {
        if self.is_smooth || self.request.is_traced {
            snapshot.with_smooth_normals()
        } else {
            snapshot
        }
    }

    fn camera(&self, snapshot: &RenderSnapshot) -> Result<Camera, CliError> {
        let mut camera = Camera::default();
        camera.reset_to_bounds(snapshot.radius);
        if self.is_orthographic {
            camera.mode = CameraMode::Orthographic;
        }
        if let Some([yaw, pitch, zoom]) = self.camera {
            if !(-89.0..=89.0).contains(&pitch) || !(0.05..=50.0).contains(&zoom) {
                return Err(CliError::invalid(
                    "--camera needs yaw and pitch in degrees, pitch from -89 to 89, and a zoom from 0.05 to 50",
                ));
            }
            camera.yaw = yaw.to_radians();
            camera.pitch = pitch.to_radians();
            camera.distance /= zoom;
        }
        Ok(camera)
    }

    fn reserve(
        &self,
        snapshot: &RenderSnapshot,
        budgets: &ProductBudgets,
    ) -> Result<isogaze_core::resources::Lease, CliError> {
        budgets
            .reserve(
                Resources {
                    memory: self.request.most_bytes(snapshot),
                    ..Resources::default()
                },
                "the picture",
            )
            .map_err(CliError::from_admission)
    }
}

pub(super) fn picture(args: &[String]) -> Result<(), CliError> {
    let options = Options::parse(args, false)?;
    let out = options.out()?;
    let is_png = out
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case("png"));
    if !is_png {
        return Err(CliError::invalid(
            "--out needs a file name that ends in .png",
        ));
    }
    let budgets = product_budgets()?;
    let mut loaded = load(&options.source, &budgets)?;
    if let Some(time) = options.time {
        loaded.chosen = nearest(&loaded.frames, time)?;
    }
    let (time, dataset) = &loaded.frames[loaded.chosen];
    let snapshot = options.snapshot(dataset, loaded.outputs.as_ref(), &options.colors, &budgets)?;
    let snapshot = options.finish(snapshot);
    let _held = options.reserve(&snapshot, &budgets)?;
    let mut painter = options.painter();
    let running = CancellationToken::default();
    let picture = painter
        .draw(
            &snapshot,
            &options.camera(&snapshot)?,
            &options.request,
            &running,
        )
        .map_err(picture_error)?;
    write_picture(&picture, out, options.overwrite, &running).map_err(picture_error)?;
    println!(
        "{}",
        json!({
            "file": out,
            "size": options.request.size,
            "samples": options.request.samples,
            "time": time,
            "field": snapshot.active_field.as_ref().map(|(_, name)| name),
            "volume": snapshot.volume.as_ref().map(|volume| volume.grid.label()),
            "path": painter.path_for(&options.request),
        })
    );
    Ok(())
}

fn nearest(frames: &[(f64, Arc<Dataset>)], time: f64) -> Result<usize, CliError> {
    frames
        .iter()
        .position(|(at, _)| (at - time).abs() <= 1e-9 * at.abs().max(1.0))
        .ok_or_else(|| {
            let times: Vec<_> = frames.iter().map(|(at, _)| at.to_string()).collect();
            CliError::invalid(format!(
                "there is no time step at {time}. The steps are {}",
                times.join(", ")
            ))
        })
}

fn particles(
    frames: &[(f64, Arc<Dataset>)],
    velocity: &str,
    association: Option<Association>,
) -> Result<Particles, CliError> {
    let refuse = |message: String| CliError {
        code: EXIT_UNSUPPORTED,
        message,
    };
    let field = frames[0]
        .1
        .fields
        .iter()
        .find(|field| {
            field.name == velocity
                && field.components == 3
                && association.is_none_or(|kind| kind == field.association)
        })
        .ok_or_else(|| {
            CliError::invalid(format!(
                "the dataset has no field named '{velocity}' with three components"
            ))
        })?;
    let seeds = Seeds::Inlet {
        samples: [SEEDS, SEEDS],
    };
    let options = TraceOptions {
        direction: TraceDirection::Forward,
        max_steps: 20_000,
        ..TraceOptions::default()
    };
    let traces = if frames.len() == 1 {
        streamlines(
            &frames[0].1,
            field.association,
            velocity,
            seeds,
            options,
            || false,
        )
        .map(|(_, traces)| traces)
    } else {
        let flow_frames: Vec<_> = frames
            .iter()
            .map(|(time, dataset)| FlowFrame {
                time: *time,
                dataset,
            })
            .collect();
        TemporalFlow::new(&flow_frames, field.association, velocity, || false).and_then(|flow| {
            flow.pathlines(
                seeds,
                frames[0].0,
                frames[frames.len() - 1].0,
                options,
                || false,
            )
        })
    }
    .map_err(|error| refuse(error.to_string()))?;
    Particles::new(&traces, frames.len() == 1)
        .ok_or_else(|| refuse("no particle moves through the model from its inlet".into()))
}

pub(super) fn movie(args: &[String]) -> Result<(), CliError> {
    let options = Options::parse(args, true)?;
    let out = options.out()?;
    let format = MovieFormat::of(out).ok_or_else(|| {
        CliError::invalid("--out needs a folder, or a file name that ends in .gif or .mp4")
    })?;
    let motion = options.motion.as_ref().ok_or_else(|| {
        CliError::invalid("a movie needs --orbit, --time-steps, or --particles <velocity>")
    })?;
    let budgets = product_budgets()?;
    let mut loaded = load(&options.source, &budgets)?;
    if let Some(time) = options.time {
        loaded.chosen = nearest(&loaded.frames, time)?;
    }
    let steps = loaded.frames.len();
    let frames = match (motion, options.frames) {
        (Motion::TimeSteps, None) => steps,
        (Motion::TimeSteps, Some(_)) => {
            return Err(CliError::invalid(
                "--time-steps shows each step once, so it takes no --frames",
            ));
        }
        (_, frames) => frames.unwrap_or(USUAL_FRAMES),
    };
    if matches!(motion, Motion::TimeSteps) && steps < 2 {
        return Err(CliError::invalid("the dataset has only one time step"));
    }
    let movie = Movie {
        frames,
        frames_per_second: options.frames_per_second,
        picture: options.request.clone(),
        format,
        destination: out,
        overwrite: options.overwrite,
        ffmpeg: "ffmpeg".into(),
    };
    movie.check().map_err(picture_error)?;
    let mut colors = options.colors.clone();
    if matches!(motion, Motion::TimeSteps) && colors.range_mode == RangeMode::Data {
        colors.range_mode = RangeMode::AllTime;
        colors.all_time_range = whole_range(&options, &loaded.frames)?;
    }
    let chosen = &loaded.frames[loaded.chosen].1;
    let first = options.snapshot(chosen, loaded.outputs.as_ref(), &colors, &budgets)?;
    let camera = options.camera(&first)?;
    let _held = options.reserve(&first, &budgets)?;
    let flow = match motion {
        Motion::Particles(velocity) => {
            Some(particles(&loaded.frames, velocity, options.association)?)
        }
        _ => None,
    };
    let still = options.finish(Arc::clone(&first));
    let mut painter = options.painter();
    movie
        .write(
            &mut painter,
            &CancellationToken::default(),
            |frame| match (motion, &flow) {
                (Motion::Orbit, _) => Ok((Arc::clone(&still), orbit(&camera, frame, frames))),
                (Motion::TimeSteps, _) => {
                    let snapshot = options
                        .snapshot(&loaded.frames[frame].1, None, &colors, &budgets)
                        .map_err(|error| error.message)?;
                    Ok((options.finish(snapshot), camera))
                }
                (Motion::Particles(_), Some(flow)) => {
                    let snapshot = with_particles(&first, flow, flow.time(frame, frames))?;
                    Ok((options.finish(snapshot), camera))
                }
                (Motion::Particles(_), None) => Err("the flow is missing".into()),
            },
            |done| {
                if done % 10 == 0 || done == frames {
                    eprintln!("{done} of {frames} frames");
                }
            },
        )
        .map_err(picture_error)?;
    println!(
        "{}",
        json!({
            "file": out,
            "frames": frames,
            "frames_per_second": options.frames_per_second,
            "size": options.request.size,
            "path": painter.path_for(&options.request),
        })
    );
    Ok(())
}

fn with_particles(
    model: &Arc<RenderSnapshot>,
    flow: &Particles,
    time: f64,
) -> Result<Arc<RenderSnapshot>, String> {
    let Some(dataset) = flow.at(time) else {
        return Ok(Arc::clone(model));
    };
    let radius = f64::from(model.radius);
    let mut colors = ColorTransfer::from(ColorMap::Plasma);
    colors.range_mode = RangeMode::Custom;
    colors.custom_range = flow.speeds();
    let style = Style {
        paint: Paint::Field {
            association: Association::Point,
            name: PARTICLE_FIELD.into(),
            display: VectorDisplay::Magnitude,
            colors,
        },
        lines: LineLook::Tubes {
            radius: 0.003 * radius,
        },
        point_radius: Some(0.012 * radius),
        ..Style::solid([255; 3])
    };
    Arc::clone(model)
        .with_layer(Arc::new(dataset), style)
        .map_err(|error| error.to_string())
}

fn whole_range(
    options: &Options,
    frames: &[(f64, Arc<Dataset>)],
) -> Result<Option<[f64; 2]>, CliError> {
    let mut range: Option<[f64; 2]> = None;
    for (_, dataset) in frames {
        let Some((association, name)) = options.shown_field(dataset)? else {
            return Ok(None);
        };
        let Some(field) = dataset.field(association, &name) else {
            continue;
        };
        let stats = field_stats(field, options.component);
        if stats.finite_count > 0 {
            let [low, high] = range.unwrap_or([stats.min, stats.max]);
            range = Some([low.min(stats.min), high.max(stats.max)]);
        }
    }
    Ok(range)
}
