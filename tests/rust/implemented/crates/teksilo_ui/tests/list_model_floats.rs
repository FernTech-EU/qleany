//! A list model's `version` moves when its rows change, and only then, for rows
//! holding floats too. With `PartialEq` a row holding a NaN never equalled
//! itself, so every refresh bumped `version` (a view refreshing the model from
//! its own `build` rebuilt at frame rate), and a zero whose sign flipped was no
//! change. Written by hand for the Rust example; see ../../../README.md.

#![cfg(not(feature = "mocks"))]

use std::rc::Rc;

use frontend::AppContext;
use teksilo::prelude::*;
use teksilo_ui::app::{self, FormState};
use teksilo_ui::session::Session;

fn booted() -> Session {
    let session = Session::new(Rc::new(AppContext::new()));
    app::bootstrap(&session);
    session
}

fn with_budget(session: &Session, budget: f64) {
    let mut row = session.workspace_projects.rows()[0].clone();
    row.budget = budget;
    session.workspace_projects.update(&row, session.stack_id);
    session.workspace_projects.refresh();
}

#[test]
fn version_moves_for_a_sign_flip_and_not_for_a_nan_read_again() {
    let session = booted();
    let form = FormState::new();
    form.title.set("floats".to_string());
    let dto = form
        .to_create_dto(&session.app_ctx, session.stack_id)
        .expect("a create DTO");
    session
        .workspace_projects
        .create(&dto, -1, session.stack_id)
        .expect("a project");
    session.workspace_projects.refresh();
    let version = session.workspace_projects.version_signal();

    with_budget(&session, f64::NAN);
    let after_nan = version.get();
    session.workspace_projects.refresh();
    session.workspace_projects.refresh();
    assert_eq!(version.get(), after_nan, "a NaN row read again is no change");

    with_budget(&session, 0.0);
    let after_zero = version.get();
    assert_ne!(after_zero, after_nan);
    with_budget(&session, -0.0);
    assert_ne!(version.get(), after_zero, "-0.0 is not 0.0");
    assert!(session.workspace_projects.rows()[0].budget.is_sign_negative());
}

/// The single-entity handle had the same blind spot: `Signal::set_if_changed`
/// decides by `==`. A refresh of a task whose weight is NaN woke the weight's
/// observers every time, and a sign flip of a zero was not shown.
#[test]
fn a_single_entity_shows_a_sign_flip_and_stays_quiet_on_a_nan_read_again() {
    use std::cell::Cell;

    use frontend::commands::task_commands;
    use frontend::direct_access::{CreateTaskDto, UpdateTaskDto};
    use teksilo_ui::singles::SingleTask;

    let session = booted();
    let form = FormState::new();
    form.title.set("owner".to_string());
    let dto = form
        .to_create_dto(&session.app_ctx, session.stack_id)
        .expect("a create DTO");
    let project = session
        .workspace_projects
        .create(&dto, -1, session.stack_id)
        .expect("a project");
    let task = task_commands::create_task(
        &session.app_ctx,
        session.stack_id,
        &CreateTaskDto {
            title: "T".into(),
            ..Default::default()
        },
        project,
        -1,
    )
    .expect("a task");
    let set_weight = |weight: f64| {
        let mut row = task_commands::get_task(&session.app_ctx, &task.id)
            .unwrap()
            .unwrap();
        row.weight = weight;
        task_commands::update_task(&session.app_ctx, session.stack_id, &UpdateTaskDto::from(row))
            .unwrap();
    };

    let single = SingleTask::new(session.app_ctx.clone());
    let wakes = Rc::new(Cell::new(0));
    let counter = wakes.clone();
    let _observer = single.weight().observe(move |_| counter.set(counter.get() + 1));

    set_weight(f64::NAN);
    single.set_id(Some(task.id));
    let after_nan = wakes.get();
    single.set_id(Some(task.id));
    single.set_id(Some(task.id));
    assert_eq!(wakes.get(), after_nan, "a NaN read again wakes nobody");

    set_weight(0.0);
    single.set_id(Some(task.id));
    set_weight(-0.0);
    single.set_id(Some(task.id));
    assert!(single.weight().get().is_sign_negative(), "the sign flip is shown");
}
