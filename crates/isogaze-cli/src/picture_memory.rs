use isogaze_core::{
    Dataset,
    admission::ProductBudgets,
    resources::{Lease, Resources},
};
use isogaze_render::RenderSnapshot;

use crate::CliError;

pub(super) struct PictureMemory<'a> {
    pub(super) budgets: &'a ProductBudgets,
    pub(super) source_share: u64,
    pub(super) copies: u64,
}

impl PictureMemory<'_> {
    fn beyond_the_source(&self, bytes: u64) -> u64 {
        bytes
            .saturating_mul(self.copies)
            .saturating_sub(self.source_share)
    }

    fn reserve(&self, shared: u64) -> Result<Lease, CliError> {
        self.budgets
            .reserve(
                Resources {
                    shared,
                    ..Resources::default()
                },
                "the picture",
            )
            .map_err(CliError::from_admission)
    }

    pub(super) fn before_building(&self, dataset: &Dataset) -> Result<Lease, CliError> {
        self.reserve(self.beyond_the_source(RenderSnapshot::expected_bytes(dataset)))
    }

    pub(super) fn after_building(&self, bytes: u64, held: &Lease) -> Result<Lease, CliError> {
        self.reserve(
            self.beyond_the_source(bytes)
                .saturating_sub(held.amount().shared),
        )
    }
}
