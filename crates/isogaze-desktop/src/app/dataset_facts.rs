use super::*;
use crate::render::{DatasetBounds, FieldStats, dataset_bounds, field_stats};
use std::sync::Weak;

#[derive(Debug, Clone)]
pub(super) struct DatasetFacts {
    dataset: Weak<Dataset>,
    display: VectorDisplay,
    pub(super) bounds: Option<DatasetBounds>,
    pub(super) fields: Vec<FieldStats>,
}

impl DatasetFacts {
    pub(super) fn of(dataset: &Arc<Dataset>, display: VectorDisplay) -> Self {
        Self {
            dataset: Arc::downgrade(dataset),
            display,
            bounds: dataset_bounds(dataset),
            fields: dataset
                .fields
                .iter()
                .map(|field| field_stats(field, display))
                .collect(),
        }
    }

    pub(super) fn is_about(&self, dataset: &Arc<Dataset>) -> bool {
        std::ptr::eq(self.dataset.as_ptr(), Arc::as_ptr(dataset))
    }

    pub(super) fn is_current(&self, dataset: &Arc<Dataset>, display: VectorDisplay) -> bool {
        self.is_about(dataset) && self.display == display
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::inside::tests::opened;

    #[test]
    fn the_numbers_of_a_dataset_come_with_its_picture_and_follow_the_display() {
        let mut app = opened("f-cube.vtu");
        let dataset = app.active_dataset.clone().unwrap();
        let facts = app.dataset_facts.clone().unwrap();
        assert!(facts.is_about(&dataset));
        assert_eq!(facts.fields.len(), dataset.fields.len());
        assert_eq!(
            facts.bounds.unwrap().max,
            dataset_bounds(&dataset).unwrap().max
        );
        app.active_field = Some((Association::Point, "grad_pressure".into()));
        app.vector_display = VectorDisplay::X;
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        let facts = app.dataset_facts.clone().unwrap();
        assert!(facts.is_current(&dataset, VectorDisplay::X));
        let other = Arc::new((*dataset).clone());
        assert!(!facts.is_about(&other));
    }
}
