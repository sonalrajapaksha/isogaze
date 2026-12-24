use crate::jobs::{JobEvent, JobManager};
use crate::render::{VolumeGrid, VolumeRequest};
use isogaze_core::{
    Dataset,
    graph::CancellationToken,
    resources::{Lease, Resources},
};
use std::sync::Arc;

#[derive(Debug)]
pub struct SampledVolume {
    pub grid: Arc<VolumeGrid>,
    pub(crate) _reserved: Lease,
}

impl JobManager {
    pub(crate) fn submit_volume(
        &mut self,
        dataset: Arc<Dataset>,
        request: VolumeRequest,
    ) -> Result<(u64, CancellationToken), String> {
        let reserved = self
            .budgets_result()?
            .reserve(
                Resources {
                    memory: request.most_bytes(),
                    ..Resources::default()
                },
                "the volume",
            )
            .map_err(|error| error.to_string())?;
        let cancellation = CancellationToken::default();
        let token = cancellation.clone();
        let job_id = self.submit_project_task(
            format!("Sample {} as a volume", request.name),
            move |job_id| {
                let result = VolumeGrid::resample(&dataset, &request, &token)
                    .map(|grid| {
                        reserved.mark_allocated();
                        SampledVolume {
                            grid: Arc::new(grid),
                            _reserved: reserved,
                        }
                    })
                    .map_err(|error| error.to_string());
                JobEvent::VolumeSampled { job_id, result }
            },
        )?;
        self.let_user_cancel(job_id, cancellation.clone());
        Ok((job_id, cancellation))
    }
}
