// A write that changes nothing is not a change: it leaves no entry on the undo
// stack, so no undo of it can overwrite what was written since. The C++/Qt
// suite checks the same in tst_undo_redo.cpp ("A write that changed nothing").

use crate::helpers::{self, TestContext};
use direct_access::*;

fn setup() -> (TestContext, helpers::Scaffold) {
    let mut ctx = TestContext::new();
    let scaffold = helpers::create_scaffold(&mut ctx);
    (ctx, scaffold)
}

pub(crate) fn set_tags(ctx: &mut TestContext, stack: Option<u64>, task: u64, tags: &[u64]) {
    task_controller::set_relationship(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        stack,
        &TaskRelationshipDto {
            id: task,
            field: TaskRelationshipField::Tags,
            right_ids: tags.to_vec(),
        },
    )
    .unwrap();
}

/// A task's tags are set to the tags it has. Another stack then adds a tag.
/// The undo of the first write gave the task its old list back, dropping the
/// tag added since.
#[test]
fn test_a_relationship_write_that_changed_nothing_has_nothing_to_undo() {
    let (mut ctx, s) = setup();
    let other = ctx.undo.create_new_stack();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    let a = helpers::create_tag(&mut ctx, s.workspace_id, "a", "#111");
    let b = helpers::create_tag(&mut ctx, s.workspace_id, "b", "#222");
    set_tags(&mut ctx, None, task, &[a]);
    ctx.undo.clear_all_stacks();

    set_tags(&mut ctx, None, task, &[a]);
    assert!(!ctx.undo.can_undo(None), "nothing changed, nothing to undo");
    set_tags(&mut ctx, Some(other), task, &[a, b]);
    ctx.undo.undo(None).unwrap();
    assert_eq!(
        task_controller::get_relationship(&ctx.db, &task, &TaskRelationshipField::Tags).unwrap(),
        vec![a, b]
    );
}

/// The same for an update that writes the values the row has.
#[test]
fn test_an_update_that_changed_nothing_has_nothing_to_undo() {
    let (mut ctx, s) = setup();
    let other = ctx.undo.create_new_stack();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    ctx.undo.clear_all_stacks();
    let same = task_controller::get(&ctx.db, &task).unwrap().unwrap();

    task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &same.clone().into()).unwrap();
    task_controller::update_with_relationships(&ctx.db, &ctx.hub, &mut ctx.undo, None, &same)
        .unwrap();
    assert!(!ctx.undo.can_undo(None), "nothing changed, nothing to undo");

    let mut renamed = same.clone();
    renamed.title = "X".into();
    task_controller::update(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        Some(other),
        &renamed.into(),
    )
    .unwrap();
    ctx.undo.undo(None).unwrap();
    assert_eq!(
        task_controller::get(&ctx.db, &task).unwrap().unwrap().title,
        "X"
    );
}

/// An update of several rows of which one changed records that one alone:
/// its undo leaves the others as they are now.
#[test]
fn test_an_update_undoes_only_the_rows_it_changed() {
    let (mut ctx, s) = setup();
    let other = ctx.undo.create_new_stack();
    let t1 = helpers::create_task(&mut ctx, s.project_id, "T1");
    let t2 = helpers::create_task(&mut ctx, s.project_id, "T2");
    ctx.undo.clear_all_stacks();
    let row1 = task_controller::get(&ctx.db, &t1).unwrap().unwrap();
    let mut row2 = task_controller::get(&ctx.db, &t2).unwrap().unwrap();
    row2.title = "T2 renamed".into();

    task_controller::update_multi(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        None,
        &[row1.clone().into(), row2.clone().into()],
    )
    .unwrap();
    let mut row1_other = row1.clone();
    row1_other.title = "T1 elsewhere".into();
    task_controller::update(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        Some(other),
        &row1_other.into(),
    )
    .unwrap();
    ctx.undo.undo(None).unwrap();

    assert_eq!(
        task_controller::get(&ctx.db, &t1).unwrap().unwrap().title,
        "T1 elsewhere"
    );
    assert_eq!(
        task_controller::get(&ctx.db, &t2).unwrap().unwrap().title,
        "T2"
    );
}

// ---------------------------------------------------------------------------
// A float is the same value when its bits are
// ---------------------------------------------------------------------------
//
// The derived `PartialEq` says a NaN differs from itself and -0.0 equals 0.0.
// Telling "changed" from "left as it was" by it recorded a rewrite of a NaN
// (whose undo wrote the NaN back over a later write), and lost a sign flip.

fn set_weight(ctx: &mut TestContext, stack: Option<u64>, task: u64, weight: f64) {
    let mut row = task_controller::get(&ctx.db, &task).unwrap().unwrap();
    row.weight = weight;
    task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, stack, &row.into()).unwrap();
}

fn weight(ctx: &TestContext, task: u64) -> f64 {
    task_controller::get(&ctx.db, &task)
        .unwrap()
        .unwrap()
        .weight
}

#[test]
fn test_rewriting_a_nan_is_no_change() {
    let (mut ctx, s) = setup();
    let other = ctx.undo.create_new_stack();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    set_weight(&mut ctx, None, task, f64::NAN);
    ctx.undo.clear_all_stacks();

    set_weight(&mut ctx, None, task, f64::NAN);
    assert!(
        !ctx.undo.can_undo(None),
        "a NaN written over a NaN changed nothing"
    );
    let same = task_controller::get(&ctx.db, &task).unwrap().unwrap();
    task_controller::update_with_relationships(&ctx.db, &ctx.hub, &mut ctx.undo, None, &same)
        .unwrap();
    assert!(!ctx.undo.can_undo(None));

    set_weight(&mut ctx, Some(other), task, 12.0);
    ctx.undo.undo(None).unwrap();
    assert_eq!(weight(&ctx, task), 12.0);
}

#[test]
fn test_a_sign_flip_of_zero_is_a_change() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    set_weight(&mut ctx, None, task, 0.0);
    ctx.undo.clear_all_stacks();

    set_weight(&mut ctx, None, task, -0.0);
    assert!(ctx.undo.can_undo(None), "-0.0 is not 0.0");
    assert!(weight(&ctx, task).is_sign_negative());
    ctx.undo.undo(None).unwrap();
    assert!(weight(&ctx, task).is_sign_positive());
    ctx.undo.redo(None).unwrap();
    assert!(weight(&ctx, task).is_sign_negative());
}

/// The same inside a list of floats.
#[test]
fn test_floats_in_a_list_compare_by_their_bits() {
    let (mut ctx, s) = setup();
    let project = |ctx: &TestContext| {
        project_controller::get(&ctx.db, &s.project_id)
            .unwrap()
            .unwrap()
    };
    let mut row = project(&ctx);
    row.scores = vec![f64::NAN, 0.0];
    project_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &row.into()).unwrap();
    ctx.undo.clear_all_stacks();

    let same = project(&ctx);
    project_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &same.into()).unwrap();
    assert!(!ctx.undo.can_undo(None));
    let mut flipped = project(&ctx);
    flipped.scores = vec![f64::NAN, -0.0];
    project_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &flipped.into()).unwrap();
    assert!(ctx.undo.can_undo(None));
}

/// An update that changed a relationship and flipped the sign of a float is
/// announced as a change of the row, not as a change of the relationship alone:
/// a listener that refreshes only the relationship would keep the old sign.
#[test]
fn test_a_sign_flip_is_announced_with_the_relationship_it_came_with() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    let tag = helpers::create_tag(&mut ctx, s.workspace_id, "t", "#111");
    set_weight(&mut ctx, None, task, 0.0);
    let rx = ctx.hub.subscribe_receiver();
    // What the writes before sent is not what this test reads.
    let _ = rx.try_iter().count();
    let mut row = task_controller::get(&ctx.db, &task).unwrap().unwrap();
    row.weight = -0.0;
    row.tags = vec![tag];
    task_controller::update_with_relationships(&ctx.db, &ctx.hub, &mut ctx.undo, None, &row)
        .unwrap();
    let updates: Vec<Option<String>> = rx
        .try_iter()
        .filter(|e| {
            e.origin
                == common::event::Origin::DirectAccess(common::event::DirectAccessEntity::Task(
                    common::event::EntityEvent::Updated,
                ))
        })
        .map(|e| e.data)
        .collect();
    assert_eq!(
        updates,
        vec![None],
        "one plain Updated for a row whose own field changed"
    );
}

// ---------------------------------------------------------------------------
// A write that recorded nothing says so
// ---------------------------------------------------------------------------
//
// `last_pushed_seq` names the entry the last write landed in, for a later
// `undo_if_head`. After a write that recorded nothing it still named the
// previous entry, so `undo_if_head` undid that unrelated entry.

#[test]
fn test_a_write_that_recorded_nothing_names_no_entry() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    let other = helpers::create_task(&mut ctx, s.project_id, "U");
    let tag = helpers::create_tag(&mut ctx, s.workspace_id, "t", "#111");
    set_tags(&mut ctx, None, task, &[tag]);
    let row = task_controller::get(&ctx.db, &task).unwrap().unwrap();
    let paths: Vec<(&str, Box<dyn Fn(&mut TestContext)>)> = vec![
        (
            "update",
            Box::new(move |ctx: &mut TestContext| {
                let row = row_of(ctx, task);
                task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &row.into())
                    .unwrap();
            }),
        ),
        (
            "update_multi",
            Box::new(move |ctx: &mut TestContext| {
                let row = row_of(ctx, task);
                task_controller::update_multi(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &[row.into()],
                )
                .unwrap();
            }),
        ),
        (
            "update_with_relationships",
            Box::new(move |ctx: &mut TestContext| {
                let row = row_of(ctx, task);
                task_controller::update_with_relationships(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &row,
                )
                .unwrap();
            }),
        ),
        (
            "update_with_relationships_multi",
            Box::new(move |ctx: &mut TestContext| {
                let row = row_of(ctx, task);
                task_controller::update_with_relationships_multi(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &[row],
                )
                .unwrap();
            }),
        ),
        (
            "set_relationship",
            Box::new(move |ctx: &mut TestContext| set_tags(ctx, None, task, &[tag])),
        ),
        (
            "move_relationship",
            Box::new(move |ctx: &mut TestContext| {
                let first = project_controller::get_relationship(
                    &ctx.db,
                    &s.project_id,
                    &ProjectRelationshipField::Tasks,
                )
                .unwrap()[0];
                project_controller::move_relationship(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &s.project_id,
                    &ProjectRelationshipField::Tasks,
                    &[first],
                    0,
                )
                .unwrap();
            }),
        ),
    ];
    let _ = row;
    for (name, no_op) in paths {
        // A real write first: it names its entry.
        let mut renamed = task_controller::get(&ctx.db, &other).unwrap().unwrap();
        renamed.title = format!("{}+", renamed.title);
        task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &renamed.into()).unwrap();
        let seq = ctx.undo.last_pushed_seq();
        assert!(seq.is_some(), "{name}: the real write names its entry");

        no_op(&mut ctx);
        assert_eq!(
            ctx.undo.last_pushed_seq(),
            None,
            "{name}: a write that recorded nothing names no entry"
        );
        assert!(
            ctx.undo.can_undo(None),
            "{name}: the earlier entry is still there"
        );
    }
}

fn row_of(ctx: &TestContext, task: u64) -> TaskDto {
    task_controller::get(&ctx.db, &task).unwrap().unwrap()
}

/// A write that changed nothing, made after an undo, keeps the redo branch:
/// it pushes nothing. The C++/Qt suite checks the same
/// (testWriteThatChangedNothingKeepsTheRedoBranch).
#[test]
fn test_a_write_that_changed_nothing_keeps_the_redo_branch() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    let a = helpers::create_tag(&mut ctx, s.workspace_id, "a", "#111");
    let b = helpers::create_tag(&mut ctx, s.workspace_id, "b", "#222");
    set_tags(&mut ctx, None, task, &[a]);
    ctx.undo.clear_all_stacks();
    set_tags(&mut ctx, None, task, &[a, b]);
    ctx.undo.undo(None).unwrap();
    assert!(ctx.undo.can_redo(None));

    set_tags(&mut ctx, None, task, &[a]);
    assert!(ctx.undo.can_redo(None));
    assert!(!ctx.undo.can_undo(None));
    ctx.undo.redo(None).unwrap();
    assert_eq!(
        task_controller::get_relationship(&ctx.db, &task, &TaskRelationshipField::Tags).unwrap(),
        vec![a, b]
    );
}

/// An optional float, and a float reached only through an enum that names
/// another enum (`TaskMark::Wrap(TaskScore::Score(f64))`), compare by their
/// bits too: the enums implement `SameValues` field by field.
#[test]
fn test_optional_and_nested_floats_compare_by_their_bits() {
    use common::entities::{TaskMark, TaskScore};
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    let write = |ctx: &mut TestContext, estimate: Option<f64>, mark: TaskMark| {
        let mut row = row_of(ctx, task);
        row.estimate = estimate;
        row.mark = mark;
        task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &row.into()).unwrap();
    };
    write(
        &mut ctx,
        Some(f64::NAN),
        TaskMark::Wrap(TaskScore::Score(f64::NAN)),
    );
    ctx.undo.clear_all_stacks();

    write(
        &mut ctx,
        Some(f64::NAN),
        TaskMark::Wrap(TaskScore::Score(f64::NAN)),
    );
    assert!(
        !ctx.undo.can_undo(None),
        "NaNs rewritten, through Option and two enums, changed nothing"
    );

    write(&mut ctx, Some(0.0), TaskMark::Wrap(TaskScore::Score(0.0)));
    ctx.undo.clear_all_stacks();
    write(&mut ctx, Some(-0.0), TaskMark::Wrap(TaskScore::Score(0.0)));
    assert!(ctx.undo.can_undo(None), "an optional -0.0 is not 0.0");
    ctx.undo.clear_all_stacks();
    write(&mut ctx, Some(-0.0), TaskMark::Wrap(TaskScore::Score(-0.0)));
    assert!(ctx.undo.can_undo(None), "a -0.0 two enums down is not 0.0");
}

/// A call that fails records nothing either, and says so: it returned before
/// the register was cleared, which then still named the previous entry.
#[test]
fn test_a_write_that_failed_names_no_entry() {
    const MISSING: u64 = 999_999;
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    let real_write = |ctx: &mut TestContext| {
        let mut row = row_of(ctx, task);
        row.title = format!("{}+", row.title);
        task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &row.into()).unwrap();
        assert!(ctx.undo.last_pushed_seq().is_some());
    };
    let failing: Vec<(&str, Box<dyn Fn(&mut TestContext) -> bool>)> = vec![
        (
            "update",
            Box::new(move |ctx: &mut TestContext| {
                let mut row = row_of(ctx, task);
                row.id = MISSING;
                task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &row.into())
                    .is_err()
            }),
        ),
        (
            "update_multi",
            Box::new(move |ctx: &mut TestContext| {
                let mut row = row_of(ctx, task);
                row.id = MISSING;
                task_controller::update_multi(&ctx.db, &ctx.hub, &mut ctx.undo, None, &[row.into()])
                    .is_err()
            }),
        ),
        (
            "update_with_relationships",
            Box::new(move |ctx: &mut TestContext| {
                let mut row = row_of(ctx, task);
                row.category = Some(MISSING);
                task_controller::update_with_relationships(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &row,
                )
                .is_err()
            }),
        ),
        (
            "update_with_relationships_multi",
            Box::new(move |ctx: &mut TestContext| {
                let mut row = row_of(ctx, task);
                row.category = Some(MISSING);
                task_controller::update_with_relationships_multi(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &[row],
                )
                .is_err()
            }),
        ),
        (
            "set_relationship",
            Box::new(move |ctx: &mut TestContext| {
                task_controller::set_relationship(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &TaskRelationshipDto {
                        id: task,
                        field: TaskRelationshipField::Tags,
                        right_ids: vec![MISSING],
                    },
                )
                .is_err()
            }),
        ),
        (
            "move_relationship",
            Box::new(move |ctx: &mut TestContext| {
                project_controller::move_relationship(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &s.project_id,
                    &ProjectRelationshipField::Tasks,
                    &[MISSING],
                    0,
                )
                .is_err()
            }),
        ),
        (
            "create",
            Box::new(move |ctx: &mut TestContext| {
                let dto = CreateTaskDto {
                    title: "X".into(),
                    category: Some(MISSING),
                    ..Default::default()
                };
                task_controller::create(
                    &ctx.db,
                    &ctx.hub,
                    &mut ctx.undo,
                    None,
                    &dto,
                    s.project_id,
                    -1,
                )
                .is_err()
            }),
        ),
    ];
    for (name, fail) in failing {
        real_write(&mut ctx);
        assert!(fail(&mut ctx), "{name}: the call fails");
        assert_eq!(
            ctx.undo.last_pushed_seq(),
            None,
            "{name}: a call that failed names no entry"
        );
    }
}
