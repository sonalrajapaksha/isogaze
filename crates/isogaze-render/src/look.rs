use crate::{ColorTransfer, Paint, RangeMode, RenderSnapshot, Style, mesh::PLAIN_COLOR};
use isogaze_core::{execution::ExecutionOutput, graph::NodeId, publication::GraphOutputs};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, PartialEq)]
pub struct Opacities {
    pub source: f32,
    pub nodes: BTreeMap<NodeId, f32>,
}

impl Default for Opacities {
    fn default() -> Self {
        Self {
            source: 1.0,
            nodes: BTreeMap::new(),
        }
    }
}

impl Opacities {
    pub(crate) fn of(&self, node: NodeId) -> u8 {
        as_byte(self.nodes.get(&node).copied().unwrap_or(1.0))
    }

    pub fn is_solid(&self) -> bool {
        self.source >= 1.0 && self.nodes.values().all(|&opacity| opacity >= 1.0)
    }

    pub(crate) fn of_source(&self) -> u8 {
        as_byte(self.source)
    }
}

fn as_byte(opacity: f32) -> u8 {
    (opacity.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl RenderSnapshot {
    pub fn with_opacities(self: Arc<Self>, opacities: Opacities) -> Arc<Self> {
        let mut snapshot = Arc::unwrap_or_clone(self);
        let source = opacities.of_source();
        for triangle in &mut snapshot.triangles {
            triangle.opacity = source;
        }
        for edge in &mut snapshot.edges {
            edge.opacity = source;
        }
        for point in &mut snapshot.points {
            point.opacity = source;
        }
        snapshot.opacities = opacities;
        Arc::new(snapshot)
    }

    pub fn without_field(self: Arc<Self>) -> Arc<Self> {
        let mut snapshot = Arc::unwrap_or_clone(self);
        for triangle in &mut snapshot.triangles {
            triangle.color = PLAIN_COLOR;
        }
        snapshot.active_field = None;
        snapshot.field_stats = None;
        Arc::new(snapshot)
    }

    pub fn with_filter_outputs(self: Arc<Self>, outputs: &GraphOutputs) -> Arc<Self> {
        if self.decimation_stride > 1 {
            return self;
        }
        outputs.iter().fold(self, |snapshot, (&node, output)| {
            let dataset = match output {
                ExecutionOutput::Surface(output) => &output.dataset,
                ExecutionOutput::Threshold(output) => &output.dataset,
                ExecutionOutput::Filtered(output) => &output.dataset,
                _ => return snapshot,
            };
            let opacity = snapshot.opacities.nodes.get(&node).copied().unwrap_or(0.0);
            if opacity <= 0.0 || dataset.cells.types.is_empty() {
                return snapshot;
            }
            let style = Style {
                opacity,
                ..snapshot.style_like_the_model(dataset)
            };
            let unchanged = Arc::clone(&snapshot);
            snapshot
                .with_layer(Arc::clone(dataset), style)
                .unwrap_or(unchanged)
        })
    }

    pub fn style_like_the_model(&self, dataset: &isogaze_core::Dataset) -> Style {
        let shown = self
            .active_field
            .as_ref()
            .filter(|(association, name)| dataset.field(*association, name).is_some());
        match shown {
            Some((association, name)) => Style {
                paint: Paint::Field {
                    association: *association,
                    name: name.clone(),
                    display: self.vector_display,
                    colors: ColorTransfer {
                        range_mode: RangeMode::Custom,
                        custom_range: self.color_domain.range,
                        log: self.color_domain.log,
                        ..self.color_transfer.clone()
                    },
                },
                ..Style::solid(PLAIN_COLOR)
            },
            None => Style::solid(PLAIN_COLOR),
        }
    }
}
