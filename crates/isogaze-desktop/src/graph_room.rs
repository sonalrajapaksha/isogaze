use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use isogaze_core::{
    Dataset,
    admission::ProductBudgets,
    execution::{estimate_filter_bytes, operation_label},
    graph::{CancellationToken, GraphRevision, Operation},
    resources::{Lease, Resources},
};

const PATIENCE: Duration = Duration::from_secs(5);
const BETWEEN_CHECKS: Duration = Duration::from_millis(20);

pub(crate) fn reserve_for_graph(
    budgets: &Result<Arc<ProductBudgets>, String>,
    graph: &GraphRevision,
    dataset: &Dataset,
    cancellation: &CancellationToken,
) -> Result<Lease, String> {
    let budget = budgets
        .as_ref()
        .map_err(|error| unknown_memory(error))?
        .budget();
    let needed = estimate_filter_bytes(graph, dataset);
    let started = Instant::now();
    loop {
        if let Ok(lease) = budget.try_reserve(Resources {
            memory: needed,
            ..Resources::default()
        }) {
            return Ok(lease);
        }
        let free = budget.available().memory;
        let promised = budget.promised();
        let free_later = free
            .saturating_add(promised.memory)
            .saturating_add(promised.shared);
        if needed > free_later {
            return Err(too_little_memory(graph, needed, free_later));
        }
        let nothing_will_change = promised == Resources::default();
        if nothing_will_change || cancellation.is_cancelled() || started.elapsed() >= PATIENCE {
            return Err(too_little_memory(graph, needed, free));
        }
        thread::sleep(BETWEEN_CHECKS);
    }
}

pub(crate) fn unknown_memory(error: &str) -> String {
    format!("Isogaze could not find out how much memory it may use: {error}")
}

pub(crate) fn too_little_memory(graph: &GraphRevision, needed: u64, free: u64) -> String {
    format!(
        "Not enough free memory for {}. It needs about {} MB and Isogaze can use {} MB now. Close other programs and try again, or open a smaller model.",
        filter_names(graph),
        needed.div_ceil(1 << 20),
        free >> 20
    )
}

fn filter_names(graph: &GraphRevision) -> String {
    let names: Vec<String> = graph
        .nodes()
        .iter()
        .filter(|node| !matches!(node.operation, Operation::Source { .. }))
        .map(|node| operation_label(&node.operation).replace('_', " "))
        .collect();
    match names.as_slice() {
        [] => "the model".into(),
        [only] => format!("the {only}"),
        [others @ .., last] => format!("the {} and {last} together", others.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{
        graph::{Node, NodeId},
        synthetic::unit_cube_pressure,
    };

    fn graph(count: u64) -> GraphRevision {
        let source = Node {
            id: NodeId(1),
            operation: Operation::Source { generation: 1 },
            inputs: vec![],
        };
        let slices = (2..2 + count).map(|id| Node {
            id: NodeId(id),
            operation: Operation::Slice {
                field: "pressure".into(),
                normal: [0.0, 0.0, 1.0],
                offset: 0.5,
            },
            inputs: vec![NodeId(1)],
        });
        GraphRevision::build(1, std::iter::once(source).chain(slices).collect()).unwrap()
    }

    #[test]
    fn a_refusal_names_the_filter_the_need_the_free_memory_and_the_remedy() {
        let cube = unit_cube_pressure(1).unwrap();
        let budgets = Ok(Arc::new(ProductBudgets::with_limits(Resources {
            memory: 100,
            ..Resources::default()
        })));
        let stop = CancellationToken::default();
        let refused = reserve_for_graph(&budgets, &graph(1), &cube, &stop).unwrap_err();
        assert_eq!(
            refused,
            "Not enough free memory for the slice. It needs about 1 MB and Isogaze can use 0 MB now. Close other programs and try again, or open a smaller model."
        );
        let two = reserve_for_graph(&budgets, &graph(2), &cube, &stop).unwrap_err();
        assert!(two.contains("the slice and slice together"), "{two}");
    }

    #[test]
    fn a_filter_that_can_never_fit_is_refused_at_once() {
        let cube = unit_cube_pressure(1).unwrap();
        let limit = Resources {
            memory: 100,
            ..Resources::default()
        };
        let budgets = Arc::new(ProductBudgets::with_limits(limit));
        let _picture = budgets.reserve(limit, "the picture").unwrap();
        let started = Instant::now();
        let stop = CancellationToken::default();
        assert!(reserve_for_graph(&Ok(budgets), &graph(1), &cube, &stop).is_err());
        assert!(started.elapsed() < PATIENCE / 2);
    }

    #[test]
    fn a_filter_waits_for_a_picture_that_is_still_taking_its_memory() {
        let cube = unit_cube_pressure(1).unwrap();
        let limit = Resources {
            memory: 1 << 20,
            ..Resources::default()
        };
        let budgets = Arc::new(ProductBudgets::with_limits(limit));
        let picture = budgets.reserve(limit, "the picture").unwrap();
        let ends = thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            drop(picture);
        });
        let stop = CancellationToken::default();
        assert!(reserve_for_graph(&Ok(budgets), &graph(1), &cube, &stop).is_ok());
        ends.join().unwrap();
    }
}
