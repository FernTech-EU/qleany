// Hand-written body of the export_project_data use case, for the functional
// tests: see tests/rust/implemented/README.md. The traits and the constructor
// are those of the scaffold generated from feature_use_case.tera.
//
// The operation does what `format` asks, so a test decides how it ends:
//
// - "fail": it fails with "disk full";
// - "fail-with-cause": it fails with "export" caused by "disk full";
// - "wait": it runs until it is cancelled, then returns a result all the
//   same, as an operation that notices too late does;
// - "stop": it runs until it is cancelled, then stops with an error, as an
//   operation that notices in time does;
// - "stop-past-no-return": it runs until it is cancelled, then fails with
//   "export" caused by "disk full", marked as an error past its point of no
//   return;
// - anything else: it completes at once.
use crate::ExportProjectDataDto;
use crate::ExportResultDto;
use anyhow::{Result, anyhow};
use common::database::QueryUnitOfWork;
use common::entities::{Comment, Project, Task};
use common::long_operation::{LongOperation, past_no_return};
use common::types::EntityId;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub trait ExportProjectDataUnitOfWorkFactoryTrait: Send + Sync {
    fn create(&self) -> Box<dyn ExportProjectDataUnitOfWorkTrait>;
}

#[macros::uow_action(entity = "Project", action = "GetRO")]
#[macros::uow_action(entity = "Project", action = "GetMultiRO")]
#[macros::uow_action(entity = "Task", action = "GetRO")]
#[macros::uow_action(entity = "Task", action = "GetMultiRO")]
#[macros::uow_action(entity = "Comment", action = "GetRO")]
#[macros::uow_action(entity = "Comment", action = "GetMultiRO")]
pub trait ExportProjectDataUnitOfWorkTrait: QueryUnitOfWork + Send + Sync {
    fn publish_export_project_data_event(&self, ids: Vec<EntityId>, data: Option<String>);
}

pub struct ExportProjectDataUseCase {
    uow_factory: Box<dyn ExportProjectDataUnitOfWorkFactoryTrait>,
    dto: ExportProjectDataDto,
}

impl ExportProjectDataUseCase {
    pub fn new(
        uow_factory: Box<dyn ExportProjectDataUnitOfWorkFactoryTrait>,
        dto: &ExportProjectDataDto,
    ) -> Self {
        ExportProjectDataUseCase {
            uow_factory,
            dto: dto.clone(),
        }
    }
}

impl LongOperation for ExportProjectDataUseCase {
    type Output = ExportResultDto;

    fn execute(
        &self,
        progress_callback: Box<dyn Fn(common::long_operation::OperationProgress) + Send>,
        cancel_flag: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<Self::Output> {
        use std::sync::atomic::Ordering;

        progress_callback(common::long_operation::OperationProgress::new(
            0.0,
            Some("Starting...".to_string()),
        ));

        let uow = self.uow_factory.create();
        uow.begin_transaction()?;
        let found = uow.get_project(&self.dto.project_id)?.is_some();
        uow.end_transaction()?;

        match self.dto.format.as_str() {
            "fail" => return Err(anyhow!("disk full")),
            "fail-with-cause" => return Err(anyhow!("disk full").context("export")),
            format @ ("wait" | "stop" | "stop-past-no-return") => {
                // Bounded, so a test that forgets to cancel fails instead of
                // hanging.
                let deadline = Instant::now() + Duration::from_secs(30);
                while !cancel_flag.load(Ordering::Relaxed) {
                    if Instant::now() > deadline {
                        return Err(anyhow!("never cancelled"));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                match format {
                    "stop" => return Err(anyhow!("stopped at a checkpoint")),
                    "stop-past-no-return" => {
                        return Err(past_no_return(anyhow!("disk full").context("export")));
                    }
                    _ => {}
                }
            }
            _ => {}
        }

        uow.publish_export_project_data_event(vec![], None);
        progress_callback(common::long_operation::OperationProgress::new(
            100.0,
            Some("completed".to_string()),
        ));
        Ok(ExportResultDto {
            data: format!("exported as {}", self.dto.format),
            total_exported: i64::from(found),
            exported_task_priorities: vec![],
        })
    }
}
