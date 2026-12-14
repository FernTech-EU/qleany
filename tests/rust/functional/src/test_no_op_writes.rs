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

fn set_tags(ctx: &mut TestContext, stack: Option<u64>, task: u64, tags: &[u64]) {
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
    task_controller::update_with_relationships(&ctx.db, &ctx.hub, &mut ctx.undo, None, &same).unwrap();
    assert!(!ctx.undo.can_undo(None), "nothing changed, nothing to undo");

    let mut renamed = same.clone();
    renamed.title = "X".into();
    task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, Some(other), &renamed.into()).unwrap();
    ctx.undo.undo(None).unwrap();
    assert_eq!(task_controller::get(&ctx.db, &task).unwrap().unwrap().title, "X");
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
    task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, Some(other), &row1_other.into()).unwrap();
    ctx.undo.undo(None).unwrap();

    assert_eq!(task_controller::get(&ctx.db, &t1).unwrap().unwrap().title, "T1 elsewhere");
    assert_eq!(task_controller::get(&ctx.db, &t2).unwrap().unwrap().title, "T2");
}
