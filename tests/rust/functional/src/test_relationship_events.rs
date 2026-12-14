// Functional tests for the events that report a change of relationships:
// which entity they name, how many there are, and what `data` carries.

use crate::helpers::{self, TestContext};
use common::event::{DirectAccessEntity, EntityEvent, Event, Origin};
use direct_access::*;

fn setup() -> (TestContext, helpers::Scaffold) {
    let mut ctx = TestContext::new();
    let scaffold = helpers::create_scaffold(&mut ctx);
    (ctx, scaffold)
}

/// Every event sent since the last call.
fn drain(ctx: &TestContext) -> Vec<Event> {
    ctx.hub.subscribe_receiver().try_iter().collect()
}

/// The `Updated` events of tasks among `events`, as `(ids, data)`.
fn task_updates(events: &[Event]) -> Vec<(Vec<u64>, Option<String>)> {
    events
        .iter()
        .filter(|e| e.origin == Origin::DirectAccess(DirectAccessEntity::Task(EntityEvent::Updated)))
        .map(|e| (e.ids.clone(), e.data.clone()))
        .collect()
}

fn set_task(ctx: &mut TestContext, task: u64, field: TaskRelationshipField, ids: &[u64]) {
    task_controller::set_relationship(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        None,
        &TaskRelationshipDto {
            id: task,
            field,
            right_ids: ids.to_vec(),
        },
    )
    .unwrap();
}

/// Removing a category clears the category of the tasks that had it. The
/// removal and its redo said nothing about those tasks; only the undo did.
#[test]
fn test_removing_a_target_announces_the_rows_that_pointed_at_it() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    let category = helpers::create_category(&mut ctx, s.workspace_id, "C");
    set_task(&mut ctx, task, TaskRelationshipField::Category, &[category]);
    drain(&ctx);

    category_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &category).unwrap();
    assert_eq!(
        task_updates(&drain(&ctx)),
        vec![(vec![task], Some("Category:".to_string()))],
        "the removal"
    );

    ctx.undo.undo(None).unwrap();
    assert_eq!(
        task_updates(&drain(&ctx)),
        vec![(vec![task], Some(format!("Category:{category}")))],
        "its undo"
    );

    ctx.undo.redo(None).unwrap();
    assert_eq!(
        task_updates(&drain(&ctx)),
        vec![(vec![task], Some("Category:".to_string()))],
        "its redo"
    );
}

/// Several rows losing the same target share one event per field: the rows
/// in `ids`, and in `data` each row's remaining ids in the same order.
#[test]
fn test_removing_a_target_announces_its_rows_in_one_event_per_field() {
    let (mut ctx, s) = setup();
    let t1 = helpers::create_task(&mut ctx, s.project_id, "T1");
    let t2 = helpers::create_task(&mut ctx, s.project_id, "T2");
    let untouched = helpers::create_task(&mut ctx, s.project_id, "T3");
    let tag = helpers::create_tag(&mut ctx, s.workspace_id, "gone", "#000");
    let kept = helpers::create_tag(&mut ctx, s.workspace_id, "kept", "#FFF");
    set_task(&mut ctx, t1, TaskRelationshipField::Tags, &[tag, kept]);
    set_task(&mut ctx, t2, TaskRelationshipField::Tags, &[tag]);
    set_task(&mut ctx, untouched, TaskRelationshipField::Tags, &[kept]);
    project_controller::set_relationship(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        None,
        &ProjectRelationshipDto {
            id: s.project_id,
            field: ProjectRelationshipField::Tags,
            right_ids: vec![kept, tag],
        },
    )
    .unwrap();
    drain(&ctx);

    tag_controller::remove_multi(&ctx.db, &ctx.hub, &mut ctx.undo, None, &[tag]).unwrap();
    let events = drain(&ctx);
    assert_eq!(
        task_updates(&events),
        vec![(vec![t1, t2], Some(format!("Tags:{kept};")))]
    );
    // The project pointed at it too, through its own field.
    let project_updates: Vec<_> = events
        .iter()
        .filter(|e| {
            e.origin == Origin::DirectAccess(DirectAccessEntity::Project(EntityEvent::Updated))
        })
        .map(|e| (e.ids.clone(), e.data.clone()))
        .collect();
    assert_eq!(
        project_updates,
        vec![(vec![s.project_id], Some(format!("Tags:{kept}")))]
    );
    // The owner's list is announced once, by the owner's own update.
    let workspace_updates = events
        .iter()
        .filter(|e| {
            e.origin == Origin::DirectAccess(DirectAccessEntity::Workspace(EntityEvent::Updated))
        })
        .count();
    assert_eq!(workspace_updates, 1);
}

/// A row nothing points at is removed without any referrer event.
#[test]
fn test_removing_an_unreferenced_target_announces_no_referrer() {
    let (mut ctx, s) = setup();
    let _task = helpers::create_task(&mut ctx, s.project_id, "T");
    let category = helpers::create_category(&mut ctx, s.workspace_id, "C");
    drain(&ctx);

    category_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &category).unwrap();
    assert_eq!(task_updates(&drain(&ctx)), vec![]);
}

/// Four tasks given a tag and one a new title, in one call: one event for the
/// retitled row and one for the tagged four, where each row and field had its
/// own event.
#[test]
fn test_a_multi_row_update_sends_one_event_per_changed_relationship() {
    let (mut ctx, s) = setup();
    let ids: Vec<u64> = (0..5)
        .map(|i| helpers::create_task(&mut ctx, s.project_id, &format!("T{i}")))
        .collect();
    let tag = helpers::create_tag(&mut ctx, s.workspace_id, "tag", "#000");
    let other = helpers::create_tag(&mut ctx, s.workspace_id, "other", "#111");
    let category = helpers::create_category(&mut ctx, s.workspace_id, "C");
    set_task(&mut ctx, ids[2], TaskRelationshipField::Tags, &[other]);
    drain(&ctx);

    let mut rows: Vec<TaskDto> = task_controller::get_multi(&ctx.db, &ids)
        .unwrap()
        .into_iter()
        .flatten()
        .collect();
    rows[0].title = "renamed".into();
    for row in &mut rows[1..] {
        row.tags.push(tag);
    }
    // One of them changes a second relationship as well.
    rows[4].category = Some(category);
    task_controller::update_with_relationships_multi(&ctx.db, &ctx.hub, &mut ctx.undo, None, &rows)
        .unwrap();

    assert_eq!(
        task_updates(&drain(&ctx)),
        vec![
            (vec![ids[0]], None),
            (vec![ids[4]], Some(format!("Category:{category}"))),
            (
                vec![ids[1], ids[2], ids[3], ids[4]],
                Some(format!("Tags:{tag};{other},{tag};{tag};{tag}"))
            ),
        ]
    );

    // The undo writes the rows back through the same call.
    ctx.undo.undo(None).unwrap();
    assert_eq!(
        task_updates(&drain(&ctx)),
        vec![
            (vec![ids[0]], None),
            (vec![ids[4]], Some("Category:".to_string())),
            (
                vec![ids[1], ids[2], ids[3], ids[4]],
                Some(format!("Tags:;{other};;"))
            ),
        ]
    );
}

/// One row keeps the form `set_relationship` uses.
#[test]
fn test_a_single_row_update_keeps_the_one_row_form() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "T");
    let tag = helpers::create_tag(&mut ctx, s.workspace_id, "tag", "#000");
    drain(&ctx);

    let mut row = task_controller::get(&ctx.db, &task).unwrap().unwrap();
    row.tags = vec![tag];
    task_controller::update_with_relationships(&ctx.db, &ctx.hub, &mut ctx.undo, None, &row)
        .unwrap();
    assert_eq!(
        task_updates(&drain(&ctx)),
        vec![(vec![task], Some(format!("Tags:{tag}")))]
    );
}
