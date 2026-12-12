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

// The typed result getters are what a caller polls: `Ok(None)` while the
// operation runs, its result once it has completed, and an error saying how
// it ended otherwise. They used to answer "not yet" forever for an operation
// that had failed or been cancelled.
//
// Two use cases of the generated project have a hand-written body here
// (tests/rust/implemented/): `export_project_data` ends the way its `format`
// asks, and `reindex_tasks`, which has no output, completes at once. The
// others are `unimplemented!()` scaffolds, so `import_project` panics, which
// the manager reports as a failure.

use common::event::{Event, LongOperationEvent, Origin};
use common::long_operation::{OperationError, OperationStatus, lock_or_recover};
use frontend::commands::project_management_commands as pm;
use frontend::commands::task_management_commands as tm;
use mobile_bridge::project_management_commands::{
    MobileProjectManagementExportProjectDataDto, MobileProjectManagementImportProjectDto,
};
use mobile_bridge::{MobileBackend, MobileError};
use project_management::{ExportProjectDataDto, ExportResultDto, ImportProjectDto};
use std::time::{Duration, Instant};

fn export(format: &str) -> ExportProjectDataDto {
    ExportProjectDataDto {
        format: format.to_string(),
        ..Default::default()
    }
}

fn mobile_export(format: &str) -> MobileProjectManagementExportProjectDataDto {
    MobileProjectManagementExportProjectDataDto {
        project_id: 1,
        format: format.to_string(),
        include_comments: false,
        project_uuid: None,
    }
}

fn wait_until_finished(ctx: &AppContext, operation_id: &str) {
    let completion = lock_or_recover(&ctx.long_operation_manager).completion_signal();
    assert!(
        completion.wait_for(operation_id, Some(Duration::from_secs(10))),
        "{operation_id} did not finish"
    );
}

/// The long operation events sent so far, with their payload.
fn long_operation_payloads(
    receiver: &flume::Receiver<Event>,
) -> Vec<(LongOperationEvent, serde_json::Value)> {
    receiver
        .try_iter()
        .filter_map(|event| match event.origin {
            Origin::LongOperation(kind) => Some((
                kind,
                event
                    .data
                    .as_deref()
                    .and_then(|data| serde_json::from_str(data).ok())
                    .unwrap_or(serde_json::Value::Null),
            )),
            _ => None,
        })
        .collect()
}

/// The kinds of the long operation events sent so far.
fn long_operation_events(receiver: &flume::Receiver<Event>) -> Vec<LongOperationEvent> {
    receiver
        .try_iter()
        .filter_map(|event| match event.origin {
            Origin::LongOperation(kind) => Some(kind),
            _ => None,
        })
        .collect()
}

#[test]
fn test_result_of_a_completed_operation_is_its_dto() {
    let ctx = AppContext::new();

    let id = pm::export_project_data(&ctx, &export("json")).unwrap();
    wait_until_finished(&ctx, &id);
    assert_eq!(
        pm::get_export_project_data_result(&ctx, &id).unwrap(),
        Some(ExportResultDto {
            data: "exported as json".to_string(),
            // No project was created in this context.
            total_exported: 0,
            exported_task_priorities: vec![],
        })
    );
    // Asking again gives the same answer, and so does asking after the
    // manager has dropped the finished operation.
    lo::cleanup_finished_operations(&ctx);
    assert!(
        pm::get_export_project_data_result(&ctx, &id)
            .unwrap()
            .is_some()
    );

    // Without an output DTO the result is `()`: `Some` once it has completed.
    let id = tm::reindex_tasks(&ctx).unwrap();
    wait_until_finished(&ctx, &id);
    assert_eq!(tm::get_reindex_tasks_result(&ctx, &id).unwrap(), Some(()));

    ctx.shutdown();
}

#[test]
fn test_result_of_a_running_operation_is_none() {
    let ctx = AppContext::new();

    let id = pm::export_project_data(&ctx, &export("wait")).unwrap();
    assert_eq!(pm::get_export_project_data_result(&ctx, &id).unwrap(), None);
    assert_eq!(
        lo::get_operation_status(&ctx, &id),
        Some(OperationStatus::Running)
    );

    assert!(lo::cancel_operation(&ctx, &id));
    wait_until_finished(&ctx, &id);
    ctx.shutdown();
}

#[test]
fn test_result_of_a_failed_operation_is_its_error() {
    let ctx = AppContext::new();

    // An error returned by the use case.
    let id = pm::export_project_data(&ctx, &export("fail")).unwrap();
    wait_until_finished(&ctx, &id);
    let err = pm::get_export_project_data_result(&ctx, &id).unwrap_err();
    assert_eq!(
        err.downcast_ref::<OperationError>(),
        Some(&OperationError::Failed {
            reason: "disk full".to_string(),
            detail: "disk full".to_string(),
        }),
        "{err:#}"
    );

    // An error with a cause: the reason is the error's own text, which is
    // what a caller reads a tag from; the whole account, causes included,
    // is the `detail`, for a caller that polls as in the `Failed` event.
    let events = ctx.event_hub.subscribe_receiver();
    let id = pm::export_project_data(&ctx, &export("fail-with-cause")).unwrap();
    wait_until_finished(&ctx, &id);
    let err = pm::get_export_project_data_result(&ctx, &id).unwrap_err();
    assert_eq!(
        err.downcast_ref::<OperationError>(),
        Some(&OperationError::Failed {
            reason: "export".to_string(),
            detail: "export: disk full".to_string(),
        }),
        "{err:#}"
    );
    let failed: Vec<_> = long_operation_payloads(&events)
        .into_iter()
        // The hub may still deliver the end of the first operation here.
        .filter(|(kind, data)| *kind == LongOperationEvent::Failed && data["id"] == id.as_str())
        .collect();
    assert_eq!(
        failed,
        vec![(
            LongOperationEvent::Failed,
            serde_json::json!({"id": id, "error": "export", "detail": "export: disk full"})
        )]
    );

    // A panic in the use case.
    let id = pm::import_project(&ctx, &ImportProjectDto::default()).unwrap();
    wait_until_finished(&ctx, &id);
    let err = pm::get_import_project_result(&ctx, &id).unwrap_err();
    match err.downcast_ref::<OperationError>() {
        Some(OperationError::Failed { reason, .. }) => assert!(
            reason.contains("ImportProjectUseCase unimplemented"),
            "unexpected reason: {reason}"
        ),
        other => panic!("expected OperationError::Failed, got {other:?} ({err:#})"),
    }

    ctx.shutdown();
}

#[test]
fn test_result_of_a_cancelled_operation_is_cancelled() {
    let ctx = AppContext::new();
    let events = ctx.event_hub.subscribe_receiver();
    let cancelled = |ctx: &AppContext, id: &str| {
        let err = pm::get_export_project_data_result(ctx, id).unwrap_err();
        assert_eq!(
            err.downcast_ref::<OperationError>(),
            Some(&OperationError::Cancelled),
            "{err:#}"
        );
    };

    // This use case stops with an error once it notices the request: that
    // is a cancellation.
    let id = pm::export_project_data(&ctx, &export("stop")).unwrap();
    assert!(lo::cancel_operation(&ctx, &id));
    wait_until_finished(&ctx, &id);
    cancelled(&ctx, &id);
    assert_eq!(
        lo::get_operation_status(&ctx, &id),
        Some(OperationStatus::Cancelled)
    );
    assert_eq!(lo::get_operation_result(&ctx, &id), None);
    // One final event, sent by the operation's end, and nothing after it.
    // The cancellation used to be announced twice, by the call and by the
    // worker.
    let kinds = long_operation_events(&events);
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == LongOperationEvent::Cancelled)
            .count(),
        1,
        "{kinds:?}"
    );
    assert_eq!(
        kinds.last(),
        Some(&LongOperationEvent::Cancelled),
        "{kinds:?}"
    );
    assert!(!kinds.contains(&LongOperationEvent::Completed), "{kinds:?}");

    ctx.shutdown();
}

/// A result the operation stores for itself while it runs is a partial
/// result: the typed getter never returns it as the operation's result, and
/// how the operation ended is the same answer after the cleanup that drops
/// its handle. A stored string without a handle used to be read there as a
/// completed operation.
#[test]
fn test_a_partial_result_is_never_the_result_of_the_operation() {
    let ctx = AppContext::new();
    let partial = ExportResultDto {
        data: "half of it".to_string(),
        ..Default::default()
    };
    let store_partial = |id: &str| {
        lock_or_recover(&ctx.long_operation_manager)
            .store_operation_result(id, partial.clone())
            .unwrap()
    };
    let outcome = |id: &str| {
        pm::get_export_project_data_result(&ctx, id)
            .map_err(|err| err.downcast_ref::<OperationError>().cloned())
    };

    // Cancelled with a partial result stored.
    let cancelled = pm::export_project_data(&ctx, &export("stop")).unwrap();
    store_partial(&cancelled);
    assert_eq!(outcome(&cancelled), Ok(None));
    assert!(lo::cancel_operation(&ctx, &cancelled));
    wait_until_finished(&ctx, &cancelled);

    // Failed with a partial result stored: the use case fails at once, so
    // the partial result is stored first, under the id it will be given.
    lock_or_recover(&ctx.long_operation_manager)
        .store_operation_result("op_2", partial.clone())
        .unwrap();
    let failed = pm::export_project_data(&ctx, &export("fail")).unwrap();
    assert_eq!(failed, "op_2");
    wait_until_finished(&ctx, &failed);

    for _ in 0..2 {
        assert_eq!(outcome(&cancelled), Err(Some(OperationError::Cancelled)));
        assert_eq!(
            outcome(&failed),
            Err(Some(OperationError::Failed {
                reason: "disk full".to_string(),
                detail: "disk full".to_string(),
            }))
        );
        assert_eq!(
            lo::get_operation_status(&ctx, &failed),
            Some(OperationStatus::Failed("disk full".to_string()))
        );
        // The partial result is still there for who asks for the string.
        assert!(lo::get_operation_result(&ctx, &cancelled).is_some());
        lo::cleanup_finished_operations(&ctx);
        assert!(lo::list_operations(&ctx).is_empty());
    }

    ctx.shutdown();
}

/// A cancel is a request. This use case notices it and returns its result
/// all the same, as an operation does once past the point where it can still
/// stop: it has completed, with that result, and says so once. The request
/// used to make it `Cancelled` and drop its result.
#[test]
fn test_an_operation_a_cancel_came_too_late_for_is_completed() {
    let ctx = AppContext::new();
    let events = ctx.event_hub.subscribe_receiver();

    let id = pm::export_project_data(&ctx, &export("wait")).unwrap();
    assert!(lo::cancel_operation(&ctx, &id));
    wait_until_finished(&ctx, &id);
    assert_eq!(
        lo::get_operation_status(&ctx, &id),
        Some(OperationStatus::Completed)
    );
    assert_eq!(
        pm::get_export_project_data_result(&ctx, &id)
            .unwrap()
            .map(|dto| dto.data),
        Some("exported as wait".to_string())
    );
    let kinds = long_operation_events(&events);
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == LongOperationEvent::Completed)
            .count(),
        1,
        "{kinds:?}"
    );
    assert!(!kinds.contains(&LongOperationEvent::Cancelled), "{kinds:?}");

    ctx.shutdown();
}

/// An error the use case marks as past its point of no return is a failure,
/// with its own text, even after a cancel was asked for.
#[test]
fn test_an_error_past_the_point_of_no_return_is_a_failure_after_a_cancel() {
    let ctx = AppContext::new();
    let events = ctx.event_hub.subscribe_receiver();

    let id = pm::export_project_data(&ctx, &export("stop-past-no-return")).unwrap();
    assert!(lo::cancel_operation(&ctx, &id));
    wait_until_finished(&ctx, &id);
    let err = pm::get_export_project_data_result(&ctx, &id).unwrap_err();
    assert_eq!(
        err.downcast_ref::<OperationError>(),
        Some(&OperationError::Failed {
            reason: "export".to_string(),
            detail: "export: disk full".to_string(),
        }),
        "{err:#}"
    );
    let ends: Vec<_> = long_operation_payloads(&events)
        .into_iter()
        .filter(|(kind, _)| {
            !matches!(
                kind,
                LongOperationEvent::Started | LongOperationEvent::Progress
            )
        })
        .collect();
    assert_eq!(
        ends,
        vec![(
            LongOperationEvent::Failed,
            serde_json::json!({"id": id, "error": "export", "detail": "export: disk full"})
        )]
    );

    ctx.shutdown();
}

#[test]
fn test_cancelling_an_operation_that_has_ended_changes_nothing() {
    let ctx = AppContext::new();
    let events = ctx.event_hub.subscribe_receiver();

    let id = pm::export_project_data(&ctx, &export("json")).unwrap();
    wait_until_finished(&ctx, &id);
    // `true`: the id is known. Nothing is cancelled.
    assert!(lo::cancel_operation(&ctx, &id));
    assert!(
        pm::get_export_project_data_result(&ctx, &id)
            .unwrap()
            .is_some()
    );
    let kinds = long_operation_events(&events);
    assert!(!kinds.contains(&LongOperationEvent::Cancelled), "{kinds:?}");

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
    let err = tm::get_reindex_tasks_result(&ctx, "op_does_not_exist").unwrap_err();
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

// The same four endings through the mobile bridge, whose result methods are
// what a mobile app polls.

/// Polls a bridge result method the way a mobile app does, until it stops
/// answering "not yet". For a failed or cancelled operation this loop used to
/// never end.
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
fn test_mobile_bridge_result_of_a_completed_operation() {
    let backend = MobileBackend::new();

    let id = backend
        .project_management_export_project_data(mobile_export("json"))
        .unwrap();
    let dto = poll(|| backend.project_management_get_export_project_data_result(id.clone()))
        .expect("the export completes");
    assert_eq!(dto.data, "exported as json");

    // Without an output DTO the method returns whether the operation has
    // completed, `false` standing for "still running".
    let id = backend.task_management_reindex_tasks().unwrap();
    let outcome = poll(|| {
        backend
            .task_management_get_reindex_tasks_result(id.clone())
            .map(|done| done.then_some(()))
    });
    assert!(outcome.is_ok(), "{outcome:?}");
    assert!(
        backend
            .task_management_get_reindex_tasks_result(id)
            .unwrap()
    );

    backend.shutdown();
}

#[test]
fn test_mobile_bridge_result_of_a_failed_operation_is_operation_failed() {
    let backend = MobileBackend::new();

    let id = backend
        .project_management_export_project_data(mobile_export("fail"))
        .unwrap();
    match poll(|| backend.project_management_get_export_project_data_result(id.clone())) {
        // The use case's own message, with nothing around it.
        Err(MobileError::OperationFailed { reason, detail }) => {
            assert_eq!(reason, "disk full");
            assert_eq!(detail, "disk full");
        }
        other => panic!("expected OperationFailed, got {other:?}"),
    }

    // An error with a cause: the reason is its own text, the outermost
    // context. The detail has the causes too, as the `Failed` event's.
    let id = backend
        .project_management_export_project_data(mobile_export("fail-with-cause"))
        .unwrap();
    match poll(|| backend.project_management_get_export_project_data_result(id.clone())) {
        Err(MobileError::OperationFailed { reason, detail }) => {
            assert_eq!(reason, "export");
            assert_eq!(detail, "export: disk full");
        }
        other => panic!("expected OperationFailed, got {other:?}"),
    }

    let id = backend
        .project_management_import_project(MobileProjectManagementImportProjectDto {
            data: String::new(),
            target_workspace_id: 1,
            tag_names: vec![],
        })
        .unwrap();
    match poll(|| backend.project_management_get_import_project_result(id.clone())) {
        Err(MobileError::OperationFailed { reason, .. }) => assert!(
            reason.contains("ImportProjectUseCase unimplemented"),
            "unexpected reason: {reason}"
        ),
        other => panic!("expected OperationFailed, got {other:?}"),
    }

    backend.shutdown();
}

#[test]
fn test_mobile_bridge_result_of_a_cancelled_operation_is_operation_cancelled() {
    let backend = MobileBackend::new();

    let id = backend
        .project_management_export_project_data(mobile_export("stop"))
        .unwrap();
    assert!(matches!(
        backend.project_management_get_export_project_data_result(id.clone()),
        Ok(None)
    ));

    assert!(backend.cancel_operation(id.clone()));
    // "Not yet" until the use case has stopped, then cancelled for every
    // later call.
    let result = poll(|| backend.project_management_get_export_project_data_result(id.clone()));
    assert!(
        matches!(result, Err(MobileError::OperationCancelled)),
        "expected OperationCancelled, got {result:?}"
    );
    for _ in 0..3 {
        let result = backend.project_management_get_export_project_data_result(id.clone());
        assert!(
            matches!(result, Err(MobileError::OperationCancelled)),
            "expected OperationCancelled, got {result:?}"
        );
    }

    // A use case that returns its result after the request (it came too
    // late) has completed, with that result.
    let id = backend
        .project_management_export_project_data(mobile_export("wait"))
        .unwrap();
    assert!(backend.cancel_operation(id.clone()));
    let dto = poll(|| backend.project_management_get_export_project_data_result(id.clone()))
        .expect("the export completes");
    assert_eq!(dto.data, "exported as wait");

    backend.shutdown();
}

#[test]
fn test_mobile_bridge_result_of_an_unknown_operation_is_operation_not_found() {
    let backend = MobileBackend::new();

    match backend.project_management_get_export_project_data_result("op_never".to_string()) {
        Err(MobileError::OperationNotFound { operation_id }) => {
            assert_eq!(operation_id, "op_never")
        }
        other => panic!("expected OperationNotFound, got {other:?}"),
    }
    assert!(matches!(
        backend.task_management_get_reindex_tasks_result("op_never".to_string()),
        Err(MobileError::OperationNotFound { .. })
    ));

    backend.shutdown();
}
