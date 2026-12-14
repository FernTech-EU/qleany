// Every write names only rows that exist: the target of each relationship it
// writes, of every kind, and the row it writes to. The C++/Qt suite checks the
// same in tst_undo_redo.cpp ("Every write names only rows that exist").

use crate::helpers::{self, TestContext};
use common::database::transactions::Transaction;
use common::direct_access::repository_factory;
use common::entities::Task;
use common::event::EventBuffer;
use direct_access::*;

const UNTRACKED: Option<u64> = Some(common::undo_redo::UNTRACKED_STACK_ID);
const MISSING: u64 = 999_999;

fn setup() -> (TestContext, helpers::Scaffold) {
    let mut ctx = TestContext::new();
    let scaffold = helpers::create_scaffold(&mut ctx);
    (ctx, scaffold)
}

fn task(ctx: &TestContext, id: u64) -> TaskDto {
    task_controller::get(&ctx.db, &id)
        .unwrap()
        .expect("the task exists")
}

fn update_with_relationships(
    ctx: &mut TestContext,
    stack: Option<u64>,
    dto: &TaskDto,
) -> anyhow::Result<TaskDto> {
    task_controller::update_with_relationships(&ctx.db, &ctx.hub, &mut ctx.undo, stack, dto)
}

// ---------------------------------------------------------------------------
// The ordinary write
// ---------------------------------------------------------------------------

/// `update_with_relationships` checked the targets of list fields only: a
/// to-one field took an id that names no row.
#[test]
fn test_update_with_relationships_refuses_a_to_one_target_that_does_not_exist() {
    let (mut ctx, s) = setup();
    let id = helpers::create_task(&mut ctx, s.project_id, "T");
    ctx.undo.clear_all_stacks();
    let mut dto = task(&ctx, id);
    dto.category = Some(MISSING);
    dto.title = "renamed".into();

    assert!(update_with_relationships(&mut ctx, None, &dto).is_err());
    let after = task(&ctx, id);
    assert_eq!(after.category, None);
    assert_eq!(after.title, "T", "nothing of the call is written");
    assert!(!ctx.undo.can_undo(None));
}

#[test]
fn test_update_with_relationships_refuses_a_list_target_that_does_not_exist() {
    let (mut ctx, s) = setup();
    let id = helpers::create_task(&mut ctx, s.project_id, "T");
    let tag = helpers::create_tag(&mut ctx, s.workspace_id, "kept", "#fff");
    let mut dto = task(&ctx, id);
    dto.tags = vec![tag, MISSING];

    assert!(update_with_relationships(&mut ctx, None, &dto).is_err());
    assert_eq!(task(&ctx, id).tags, Vec::<u64>::new());
}

/// `create` checked list fields only, as the update did.
#[test]
fn test_create_refuses_a_to_one_target_that_does_not_exist() {
    let (mut ctx, s) = setup();
    let dto = CreateTaskDto {
        title: "T".into(),
        category: Some(MISSING),
        ..Default::default()
    };
    let before = project_controller::get_relationship(
        &ctx.db,
        &s.project_id,
        &ProjectRelationshipField::Tasks,
    )
    .unwrap();

    assert!(
        task_controller::create(
            &ctx.db,
            &ctx.hub,
            &mut ctx.undo,
            None,
            &dto,
            s.project_id,
            -1
        )
        .is_err()
    );
    assert_eq!(
        project_controller::get_relationship(
            &ctx.db,
            &s.project_id,
            &ProjectRelationshipField::Tasks
        )
        .unwrap(),
        before
    );
    assert!(task_controller::get_all(&ctx.db).unwrap().is_empty());
}

/// A required to-one field holds 0 until it is given a row: 0 names no row and
/// is not a target to check. A project is created before its settings.
#[test]
fn test_create_accepts_a_required_to_one_field_not_given_yet() {
    let (mut ctx, s) = setup();
    let project = helpers::create_project(&mut ctx, s.workspace_id, "P2");
    assert!(
        project_controller::get(&ctx.db, &project)
            .unwrap()
            .is_some()
    );
}

// ---------------------------------------------------------------------------
// Its undo and its redo
// ---------------------------------------------------------------------------

/// A task's category is changed from c1 to c2, then c1 is removed on another
/// stack. The undo would give the task back a category that does not exist:
/// it fails and changes nothing, each time it is asked.
#[test]
fn test_undo_of_update_with_relationships_fails_while_the_old_target_is_gone() {
    let (mut ctx, s) = setup();
    let id = helpers::create_task(&mut ctx, s.project_id, "T");
    let c1 = helpers::create_category(&mut ctx, s.workspace_id, "c1");
    let c2 = helpers::create_category(&mut ctx, s.workspace_id, "c2");
    let mut dto = task(&ctx, id);
    dto.category = Some(c1);
    update_with_relationships(&mut ctx, None, &dto).unwrap();
    ctx.undo.clear_all_stacks();

    let mut dto = task(&ctx, id);
    dto.category = Some(c2);
    update_with_relationships(&mut ctx, None, &dto).unwrap();
    category_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &c1).unwrap();

    for _ in 0..2 {
        assert!(ctx.undo.undo(None).is_err());
        assert_eq!(task(&ctx, id).category, Some(c2));
        assert!(ctx.undo.can_undo(None));
        assert!(!ctx.undo.can_redo(None));
    }
}

/// The redo has the same duty: a task is given category c1, the update is
/// undone, the category is removed on another stack, then the update redone.
#[test]
fn test_redo_of_update_with_relationships_fails_while_the_target_is_gone() {
    let (mut ctx, s) = setup();
    let id = helpers::create_task(&mut ctx, s.project_id, "T");
    let c1 = helpers::create_category(&mut ctx, s.workspace_id, "c1");
    ctx.undo.clear_all_stacks();

    let mut dto = task(&ctx, id);
    dto.category = Some(c1);
    update_with_relationships(&mut ctx, None, &dto).unwrap();
    ctx.undo.undo(None).unwrap();
    assert_eq!(task(&ctx, id).category, None);
    category_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &c1).unwrap();

    for _ in 0..2 {
        assert!(ctx.undo.redo(None).is_err());
        assert_eq!(task(&ctx, id).category, None);
        assert!(ctx.undo.can_redo(None));
        assert!(!ctx.undo.can_undo(None));
    }
}

// ---------------------------------------------------------------------------
// The row written to
// ---------------------------------------------------------------------------

/// The store's `update` wrote a row that did not exist: called by a feature's
/// unit of work with the id of a removed row, it brought the row back, under
/// no owner.
#[test]
fn test_an_update_of_a_row_that_does_not_exist_writes_nothing() {
    let (ctx, _) = setup();
    let mut tx = Transaction::begin_write_transaction(&ctx.db).unwrap();
    let mut events = EventBuffer::new();
    let mut tasks = repository_factory::write::create_task_repository(&tx).unwrap();
    let ghost = Task {
        id: MISSING,
        title: "ghost".into(),
        ..Default::default()
    };
    assert!(tasks.update(&mut events, &ghost).is_err());
    assert!(
        tasks
            .update_multi(&mut events, std::slice::from_ref(&ghost))
            .is_err()
    );
    assert!(
        tasks
            .update_with_relationships(&mut events, &ghost)
            .is_err()
    );
    assert!(tasks.get(&MISSING).unwrap().is_none());
    drop(tasks);
    tx.commit().unwrap();
    assert!(task_controller::get(&ctx.db, &MISSING).unwrap().is_none());
}

/// A self-referential list may name a row created in the same batch, by the
/// id it is given; 0 is no id and names no row. The C++/Qt suite checks the
/// same (testCreateRefusesZeroInSelfReferentialList).
#[test]
fn test_create_refuses_zero_in_a_self_referential_list() {
    let (mut ctx, s) = setup();
    let first = helpers::create_task(&mut ctx, s.project_id, "First");
    let zero = CreateTaskDto {
        title: "T".into(),
        blocked_by: vec![0],
        ..Default::default()
    };
    assert!(
        task_controller::create(
            &ctx.db,
            &ctx.hub,
            &mut ctx.undo,
            None,
            &zero,
            s.project_id,
            -1
        )
        .is_err()
    );
    assert_eq!(task_controller::get_all(&ctx.db).unwrap().len(), 1);

    let real = CreateTaskDto {
        title: "T".into(),
        blocked_by: vec![first],
        ..Default::default()
    };
    let created = task_controller::create(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        None,
        &real,
        s.project_id,
        -1,
    )
    .unwrap();
    assert_eq!(created.blocked_by, vec![first]);
}
