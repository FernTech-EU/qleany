// Hand-written body of the reindex_tasks use case, for the functional tests:
// see tests/rust/implemented/README.md. The traits and the constructor are
// those of the scaffold generated from feature_use_case.tera.
//
// It has nothing to return and completes at once: the case of a long
// operation whose result says only that it has finished.
use anyhow::Result;
use common::database::CommandUnitOfWork;
use common::entities::Task;
use common::long_operation::LongOperation;
use common::types::EntityId;
use std::sync::Arc;

pub trait ReindexTasksUnitOfWorkFactoryTrait: Send + Sync {
    fn create(&self) -> Box<dyn ReindexTasksUnitOfWorkTrait>;
}

#[macros::uow_action(entity = "Task", action = "Get")]
#[macros::uow_action(entity = "Task", action = "GetMulti")]
#[macros::uow_action(entity = "Task", action = "Snapshot")]
#[macros::uow_action(entity = "Task", action = "Restore")]
pub trait ReindexTasksUnitOfWorkTrait: CommandUnitOfWork + Send + Sync {
    fn publish_reindex_tasks_event(&self, ids: Vec<EntityId>, data: Option<String>);
}

pub struct ReindexTasksUseCase {
    uow_factory: Box<dyn ReindexTasksUnitOfWorkFactoryTrait>,
}

impl ReindexTasksUseCase {
    pub fn new(uow_factory: Box<dyn ReindexTasksUnitOfWorkFactoryTrait>) -> Self {
        ReindexTasksUseCase { uow_factory }
    }
}

impl LongOperation for ReindexTasksUseCase {
    type Output = ();

    fn execute(
        &self,
        progress_callback: Box<dyn Fn(common::long_operation::OperationProgress) + Send>,
        _cancel_flag: Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<()> {
        let mut uow = self.uow_factory.create();
        uow.begin_transaction()?;
        uow.commit()?;

        uow.publish_reindex_tasks_event(vec![], None);
        progress_callback(common::long_operation::OperationProgress::new(
            100.0,
            Some("completed".to_string()),
        ));
        Ok(())
    }
}
