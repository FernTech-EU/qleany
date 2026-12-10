// Functional tests for the generated cross-cutting long-operation commands
// (frontend::commands::long_operation_commands).
//
// These commands are feature-agnostic: they only take the opaque operation id.
// Against a fresh AppContext (no operations started) the generic surface must
// behave gracefully — unknown ids return None/false, listings are empty, and
// cleanup is a no-op. This smoke-tests that the generated module is importable
// and that every wrapper correctly delegates to the shared LongOperationManager.

use frontend::AppContext;
use frontend::commands::long_operation_commands as lo;

#[test]
fn test_generic_surface_on_empty_context() {
    let ctx = AppContext::new();

    // Unknown operation id -> graceful "not found" everywhere.
    assert!(!lo::cancel_operation(&ctx, "op_does_not_exist"));
    assert!(lo::get_operation_status(&ctx, "op_does_not_exist").is_none());
    assert!(lo::get_operation_progress(&ctx, "op_does_not_exist").is_none());
    assert!(lo::is_operation_finished(&ctx, "op_does_not_exist").is_none());
    assert!(lo::get_operation_result(&ctx, "op_does_not_exist").is_none());

    // No operations tracked yet.
    assert!(lo::list_operations(&ctx).is_empty());
    assert!(lo::get_operations_summary(&ctx).is_empty());

    // Cleanup on an empty manager must not panic and must stay empty.
    lo::cleanup_finished_operations(&ctx);
    assert!(lo::list_operations(&ctx).is_empty());

    ctx.shutdown();
}

// The typed result getters are what a caller polls. The use cases of the
// generated project are `unimplemented!()` scaffolds, so every long operation
// started here fails at once: exactly the case where `get_<use_case>_result`
// used to answer "not yet" forever, leaving the `LongOperationFailed` event as
// the only trace of the failure.

use common::long_operation::{OperationError, lock_or_recover};
use frontend::commands::project_management_commands as pm;
use frontend::commands::task_management_commands as tm;
use mobile_bridge::{MobileBackend, MobileError};
use std::time::{Duration, Instant};

fn wait_until_finished(ctx: &AppContext, operation_id: &str) {
    let completion = lock_or_recover(&ctx.long_operation_manager).completion_signal();
    assert!(
        completion.wait_for(operation_id, Some(Duration::from_secs(10))),
        "{operation_id} did not finish"
    );
}

#[test]
fn test_result_of_a_failed_operation_is_its_error() {
    let ctx = AppContext::new();

    let with_output =
        pm::export_project_data(&ctx, &project_management::ExportProjectDataDto::default())
            .unwrap();
    wait_until_finished(&ctx, &with_output);
    let err = pm::get_export_project_data_result(&ctx, &with_output).unwrap_err();
    match err.downcast_ref::<OperationError>() {
        Some(OperationError::Failed(reason)) => assert!(
            reason.contains("ExportProjectDataUseCase unimplemented"),
            "unexpected reason: {reason}"
        ),
        other => panic!("expected OperationError::Failed, got {other:?} ({err:#})"),
    }

    // A long operation without an output DTO reports its failure the same way.
    let without_output = tm::reindex_tasks(&ctx).unwrap();
    wait_until_finished(&ctx, &without_output);
    let err = tm::get_reindex_tasks_result(&ctx, &without_output).unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OperationError>(),
        Some(OperationError::Failed(_))
    ));

    ctx.shutdown();
}

#[test]
fn test_result_of_an_unknown_operation_is_an_error() {
    let ctx = AppContext::new();

    let err = pm::get_export_project_data_result(&ctx, "op_does_not_exist").unwrap_err();
    assert_eq!(
        err.downcast_ref::<OperationError>(),
        Some(&OperationError::NotFound("op_does_not_exist".to_string()))
    );
    assert_eq!(
        lo::get_operation_outcome(&ctx, "op_does_not_exist"),
        Err(OperationError::NotFound("op_does_not_exist".to_string()))
    );

    ctx.shutdown();
}

/// Polls a bridge result method the way a mobile app does, until it stops
/// answering "not yet". Before the fix this loop never ended.
fn poll<T>(mut get: impl FnMut() -> Result<Option<T>, MobileError>) -> Result<T, MobileError> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match get() {
            Ok(Some(value)) => return Ok(value),
            Ok(None) => {
                assert!(Instant::now() < deadline, "the result never settled");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(error),
        }
    }
}

#[test]
fn test_mobile_bridge_result_of_a_failed_operation_is_operation_failed() {
    use mobile_bridge::project_management_commands::MobileProjectManagementExportProjectDataDto;

    let backend = MobileBackend::new();

    let id = backend
        .project_management_export_project_data(MobileProjectManagementExportProjectDataDto {
            project_id: 1,
            format: "json".to_string(),
            include_comments: false,
            project_uuid: None,
        })
        .unwrap();
    match poll(|| backend.project_management_get_export_project_data_result(id.clone())) {
        Err(MobileError::OperationFailed { reason }) => assert!(
            reason.contains("ExportProjectDataUseCase unimplemented"),
            "unexpected reason: {reason}"
        ),
        other => panic!("expected OperationFailed, got {other:?}"),
    }

    // Without an output DTO the method returns whether the operation has
    // completed, `false` standing for "still running".
    let id = backend.task_management_reindex_tasks().unwrap();
    let outcome = poll(|| {
        backend
            .task_management_get_reindex_tasks_result(id.clone())
            .map(|done| done.then_some(()))
    });
    assert!(matches!(outcome, Err(MobileError::OperationFailed { .. })));

    backend.shutdown();
}
