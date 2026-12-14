// Functional tests for what an undo or a redo leaves behind when the store
// changed between a command and its undo: a restore writes only what an
// ordinary write could, a failed step changes nothing, and an event names a
// row only when that row changed.

use crate::helpers::{self, TestContext};
use common::event::{DirectAccessEntity, EntityEvent, Event, Origin, UndoRedoEvent};
use direct_access::*;

const UNTRACKED: Option<u64> = Some(common::undo_redo::UNTRACKED_STACK_ID);

fn setup() -> (TestContext, helpers::Scaffold) {
    let mut ctx = TestContext::new();
    let scaffold = helpers::create_scaffold(&mut ctx);
    (ctx, scaffold)
}

/// Every event sent since the last call.
fn drain(ctx: &TestContext) -> Vec<Event> {
    ctx.hub.subscribe_receiver().try_iter().collect()
}

/// The events of `origin` among `events`, as `(ids, data)`.
fn of(events: &[Event], origin: Origin) -> Vec<(Vec<u64>, Option<String>)> {
    events
        .iter()
        .filter(|e| e.origin == origin)
        .map(|e| (e.ids.clone(), e.data.clone()))
        .collect()
}

fn task_updated() -> Origin {
    Origin::DirectAccess(DirectAccessEntity::Task(EntityEvent::Updated))
}

fn project_updated() -> Origin {
    Origin::DirectAccess(DirectAccessEntity::Project(EntityEvent::Updated))
}

fn set_task(
    ctx: &mut TestContext,
    stack: Option<u64>,
    task: u64,
    field: TaskRelationshipField,
    ids: &[u64],
) {
    task_controller::set_relationship(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        stack,
        &TaskRelationshipDto {
            id: task,
            field,
            right_ids: ids.to_vec(),
        },
    )
    .unwrap();
}

fn set_project(
    ctx: &mut TestContext,
    stack: Option<u64>,
    project: u64,
    field: ProjectRelationshipField,
    ids: &[u64],
) {
    project_controller::set_relationship(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        stack,
        &ProjectRelationshipDto {
            id: project,
            field,
            right_ids: ids.to_vec(),
        },
    )
    .unwrap();
}

fn project_field(ctx: &TestContext, project: u64, field: ProjectRelationshipField) -> Vec<u64> {
    project_controller::get_relationship(&ctx.db, &project, &field).unwrap()
}

fn task_title(ctx: &TestContext, task: u64) -> String {
    task_controller::get(&ctx.db, &task).unwrap().unwrap().title
}

fn create_settings(ctx: &mut TestContext, stack: Option<u64>, project: u64) -> u64 {
    project_settings_controller::create(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        stack,
        &CreateProjectSettingsDto::default(),
        project,
        -1,
    )
    .unwrap()
    .id
}

// ---------------------------------------------------------------------------
// A step that fails changes nothing
// ---------------------------------------------------------------------------

/// A group that removes a project's settings and renames a task. Its undo
/// fails on the settings, whose place another took: the rename, undone
/// first, must not stay undone.
#[test]
fn test_a_failed_undo_of_a_group_changes_nothing() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "Old");
    let first = s.project_settings_id;

    ctx.undo.begin_composite(None).unwrap();
    project_settings_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &first).unwrap();
    let mut renamed: UpdateTaskDto = task_controller::get(&ctx.db, &task)
        .unwrap()
        .unwrap()
        .into();
    renamed.title = "New".into();
    task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &renamed).unwrap();
    ctx.undo.end_composite();
    let second = create_settings(&mut ctx, UNTRACKED, s.project_id);
    let undo_entries = ctx.undo.get_stack_size(0);
    drain(&ctx);

    assert!(ctx.undo.undo(None).is_err());

    assert_eq!(
        task_title(&ctx, task),
        "New",
        "the rename is not left undone"
    );
    assert_eq!(
        project_field(&ctx, s.project_id, ProjectRelationshipField::Settings),
        vec![second]
    );
    assert!(
        project_settings_controller::get(&ctx.db, &first)
            .unwrap()
            .is_none()
    );
    assert_eq!(ctx.undo.get_stack_size(0), undo_entries);
    assert_eq!(ctx.undo.get_redo_stack_size(0), 0);
    let events = drain(&ctx);
    assert_eq!(
        of(&events, Origin::UndoRedo(UndoRedoEvent::Undone)),
        vec![],
        "nothing was undone"
    );
    // The rename was taken back and put back, each step with its own event:
    // the last one a listener hears leaves it on the stored title.
    assert_eq!(of(&events, task_updated()).len(), 2);

    // Once the place is free the whole group undoes, and redoes.
    project_settings_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &second)
        .unwrap();
    ctx.undo.undo(None).unwrap();
    assert_eq!(task_title(&ctx, task), "Old");
    assert_eq!(
        project_field(&ctx, s.project_id, ProjectRelationshipField::Settings),
        vec![first]
    );
    ctx.undo.redo(None).unwrap();
    assert_eq!(task_title(&ctx, task), "New");
    assert_eq!(
        project_field(&ctx, s.project_id, ProjectRelationshipField::Settings),
        Vec::<u64>::new()
    );
}

/// The redo of a create meets the same case as the undo of a removal: the
/// place its child had was given to another. It fails, changes nothing, and
/// stays on the redo stack until the place is free.
#[test]
fn test_redo_create_into_a_taken_one_to_one_place_fails_and_changes_nothing() {
    let (mut ctx, s) = setup();
    project_settings_controller::remove(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        UNTRACKED,
        &s.project_settings_id,
    )
    .unwrap();

    let first = create_settings(&mut ctx, None, s.project_id);
    ctx.undo.undo(None).unwrap();
    let second = create_settings(&mut ctx, UNTRACKED, s.project_id);
    drain(&ctx);

    assert!(ctx.undo.redo(None).is_err());
    assert_eq!(
        project_field(&ctx, s.project_id, ProjectRelationshipField::Settings),
        vec![second]
    );
    assert!(
        project_settings_controller::get(&ctx.db, &first)
            .unwrap()
            .is_none()
    );
    assert_eq!(ctx.undo.get_redo_stack_size(0), 1);
    assert_eq!(drain(&ctx).len(), 0, "a failed redo sends nothing");

    project_settings_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &second)
        .unwrap();
    ctx.undo.redo(None).unwrap();
    assert_eq!(
        project_field(&ctx, s.project_id, ProjectRelationshipField::Settings),
        vec![first]
    );
}

// ---------------------------------------------------------------------------
// A restored row points only at rows that exist
// ---------------------------------------------------------------------------

/// A project is removed, then the rows its fields and its task's fields
/// pointed at. Undoing the project's removal brings it back without them.
#[test]
fn test_undo_remove_drops_the_targets_removed_since() {
    let (mut ctx, s) = setup();
    let project = helpers::create_project(&mut ctx, s.workspace_id, "P2");
    let member = helpers::create_team_member(&mut ctx, s.workspace_id, "M", "m@example.org");
    let gone_tag = helpers::create_tag(&mut ctx, s.workspace_id, "gone", "#111111");
    let kept_tag = helpers::create_tag(&mut ctx, s.workspace_id, "kept", "#222222");
    let category = helpers::create_category(&mut ctx, s.workspace_id, "C");
    let task = helpers::create_task(&mut ctx, project, "K");
    set_project(
        &mut ctx,
        None,
        project,
        ProjectRelationshipField::Lead,
        &[member],
    );
    set_project(
        &mut ctx,
        None,
        project,
        ProjectRelationshipField::Tags,
        &[gone_tag, kept_tag],
    );
    set_task(
        &mut ctx,
        None,
        task,
        TaskRelationshipField::Category,
        &[category],
    );
    set_task(
        &mut ctx,
        None,
        task,
        TaskRelationshipField::Tags,
        &[kept_tag, gone_tag],
    );

    project_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &project).unwrap();
    team_member_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &member).unwrap();
    tag_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &gone_tag).unwrap();
    category_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &category).unwrap();
    ctx.undo.undo(None).unwrap();

    let restored = project_controller::get(&ctx.db, &project).unwrap().unwrap();
    assert_eq!(restored.lead, None);
    assert_eq!(restored.tags, vec![kept_tag]);
    assert_eq!(restored.tasks, vec![task]);
    let restored_task = task_controller::get(&ctx.db, &task).unwrap().unwrap();
    assert_eq!(restored_task.category, None);
    assert_eq!(restored_task.tags, vec![kept_tag]);

    // What was read can be written back: every id in it exists.
    project_controller::update_with_relationships(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        UNTRACKED,
        &restored,
    )
    .unwrap();
}

// ---------------------------------------------------------------------------
// A restore writes and announces only rows that exist
// ---------------------------------------------------------------------------

/// A category is removed, then the task that had it. Undoing the category's
/// removal says nothing about the task and keeps no row for it.
#[test]
fn test_undo_remove_leaves_a_referrer_removed_since_alone() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "K");
    let category = helpers::create_category(&mut ctx, s.workspace_id, "C");
    set_task(
        &mut ctx,
        None,
        task,
        TaskRelationshipField::Category,
        &[category],
    );

    category_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &category).unwrap();
    task_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &task).unwrap();
    drain(&ctx);
    ctx.undo.undo(None).unwrap();

    assert_eq!(of(&drain(&ctx), task_updated()), vec![]);
    assert!(
        category_controller::get(&ctx.db, &category)
            .unwrap()
            .is_some()
    );
    // No row was written for the task: removing the category again finds no
    // referrer to announce.
    category_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &category).unwrap();
    assert_eq!(of(&drain(&ctx), task_updated()), vec![]);
}

/// The same for an exclusive field: a member led a project, the member is
/// removed, then the project. The restored member is free to lead another.
#[test]
fn test_undo_remove_leaves_an_exclusive_referrer_removed_since_alone() {
    let (mut ctx, s) = setup();
    let project = helpers::create_project(&mut ctx, s.workspace_id, "P2");
    let member = helpers::create_team_member(&mut ctx, s.workspace_id, "M", "m@example.org");
    set_project(
        &mut ctx,
        None,
        project,
        ProjectRelationshipField::Lead,
        &[member],
    );

    team_member_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &member).unwrap();
    project_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &project).unwrap();
    drain(&ctx);
    ctx.undo.undo(None).unwrap();

    assert_eq!(of(&drain(&ctx), project_updated()), vec![]);
    set_project(
        &mut ctx,
        UNTRACKED,
        s.project_id,
        ProjectRelationshipField::Lead,
        &[member],
    );
    assert_eq!(
        project_field(&ctx, s.project_id, ProjectRelationshipField::Lead),
        vec![member]
    );
}

/// A task is removed, then its project. The task cannot come back under a
/// project that does not exist: the undo fails and changes nothing.
#[test]
fn test_undo_remove_fails_while_the_owner_is_gone() {
    let (mut ctx, s) = setup();
    let project = helpers::create_project(&mut ctx, s.workspace_id, "P2");
    let task = helpers::create_task(&mut ctx, project, "K");
    let comment = helpers::create_comment(&mut ctx, task, "c");

    task_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &task).unwrap();
    project_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &project).unwrap();
    let undo_entries = ctx.undo.get_stack_size(0);
    drain(&ctx);

    let refused = ctx.undo.undo(None).unwrap_err();
    assert!(
        refused.to_string().contains("no longer exists"),
        "the error says why: {refused}"
    );
    assert!(task_controller::get(&ctx.db, &task).unwrap().is_none());
    assert!(
        comment_controller::get(&ctx.db, &comment)
            .unwrap()
            .is_none()
    );
    assert_eq!(drain(&ctx).len(), 0, "a failed undo sends nothing");
    assert_eq!(ctx.undo.get_stack_size(0), undo_entries);
    assert_eq!(ctx.undo.get_redo_stack_size(0), 0);
}

// ---------------------------------------------------------------------------
// The other relationship kinds
// ---------------------------------------------------------------------------

/// Removing a member tells the project it led (a weak one-to-one field).
#[test]
fn test_removing_a_target_announces_a_one_to_one_referrer() {
    let (mut ctx, s) = setup();
    let member = helpers::create_team_member(&mut ctx, s.workspace_id, "M", "m@example.org");
    set_project(
        &mut ctx,
        None,
        s.project_id,
        ProjectRelationshipField::Lead,
        &[member],
    );
    drain(&ctx);

    team_member_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &member).unwrap();
    assert_eq!(
        of(&drain(&ctx), project_updated()),
        vec![(vec![s.project_id], Some("Lead:".to_string()))]
    );
    ctx.undo.undo(None).unwrap();
    assert_eq!(
        of(&drain(&ctx), project_updated()),
        vec![(vec![s.project_id], Some(format!("Lead:{member}")))]
    );
}

/// Removing a tag tells the rows that held it in a weak one-to-many list: a
/// system's pinned tags and a workspace's featured tags.
#[test]
fn test_removing_a_target_announces_its_one_to_many_referrers() {
    let (mut ctx, s) = setup();
    let system = system_controller::create(
        &ctx.db,
        &ctx.hub,
        &CreateSystemDto::default(),
        s.root_id,
        -1,
    )
    .unwrap()
    .id;
    let pinned = helpers::create_tag(&mut ctx, s.workspace_id, "pinned", "#111111");
    let other = helpers::create_tag(&mut ctx, s.workspace_id, "other", "#222222");
    system_controller::set_relationship(
        &ctx.db,
        &ctx.hub,
        &SystemRelationshipDto {
            id: system,
            field: SystemRelationshipField::PinnedTags,
            right_ids: vec![other, pinned],
        },
    )
    .unwrap();
    workspace_controller::set_relationship(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        None,
        &WorkspaceRelationshipDto {
            id: s.workspace_id,
            field: WorkspaceRelationshipField::FeaturedTags,
            right_ids: vec![pinned],
        },
    )
    .unwrap();
    drain(&ctx);

    tag_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &pinned).unwrap();
    let events = drain(&ctx);
    assert_eq!(
        of(
            &events,
            Origin::DirectAccess(DirectAccessEntity::System(EntityEvent::Updated))
        ),
        vec![(vec![system], Some(format!("PinnedTags:{other}")))]
    );
    assert!(
        of(
            &events,
            Origin::DirectAccess(DirectAccessEntity::Workspace(EntityEvent::Updated))
        )
        .contains(&(vec![s.workspace_id], Some("FeaturedTags:".to_string())))
    );
}

/// A workspace that featured a tag of another workspace is removed, and a
/// third workspace features that tag meanwhile (a weak one-to-many list: a
/// tag is featured once). The restored workspace does not take it back.
#[test]
fn test_undo_remove_does_not_take_back_a_one_to_many_target_held_since() {
    let (mut ctx, s) = setup();
    let other_workspace = |ctx: &mut TestContext| {
        let root =
            root_controller::create_orphan(&ctx.db, &ctx.hub, &CreateRootDto::default()).unwrap();
        workspace_controller::create(
            &ctx.db,
            &ctx.hub,
            &mut ctx.undo,
            UNTRACKED,
            &CreateWorkspaceDto::default(),
            root.id,
            -1,
        )
        .unwrap()
        .id
    };
    let removed = other_workspace(&mut ctx);
    let taker = other_workspace(&mut ctx);
    let tag = helpers::create_tag(&mut ctx, s.workspace_id, "T", "#111111");
    let feature = |ctx: &mut TestContext, workspace: u64| {
        workspace_controller::set_relationship(
            &ctx.db,
            &ctx.hub,
            &mut ctx.undo,
            UNTRACKED,
            &WorkspaceRelationshipDto {
                id: workspace,
                field: WorkspaceRelationshipField::FeaturedTags,
                right_ids: vec![tag],
            },
        )
        .unwrap();
    };
    let featured = |ctx: &TestContext, workspace: u64| {
        workspace_controller::get_relationship(
            &ctx.db,
            &workspace,
            &WorkspaceRelationshipField::FeaturedTags,
        )
        .unwrap()
    };
    feature(&mut ctx, removed);

    workspace_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &removed).unwrap();
    feature(&mut ctx, taker);
    ctx.undo.undo(None).unwrap();

    assert_eq!(featured(&ctx, taker), vec![tag]);
    assert_eq!(featured(&ctx, removed), Vec::<u64>::new());
}

// ---------------------------------------------------------------------------
// Lists: where a restored child goes, and moves that move nothing
// ---------------------------------------------------------------------------

fn project_tasks(ctx: &TestContext, project: u64) -> Vec<u64> {
    project_field(ctx, project, ProjectRelationshipField::Tasks)
}

fn move_tasks(ctx: &mut TestContext, project: u64, tasks: &[u64], index: i32) {
    project_controller::move_relationship(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        None,
        &project,
        &ProjectRelationshipField::Tasks,
        tasks,
        index,
    )
    .unwrap();
}

/// A task removed from an ordered list comes back after the task that
/// preceded it, wherever the list was reordered to meanwhile.
#[test]
fn test_undo_remove_puts_a_child_back_after_the_neighbour_it_had() {
    let (mut ctx, s) = setup();
    let a = helpers::create_task(&mut ctx, s.project_id, "A");
    let b = helpers::create_task(&mut ctx, s.project_id, "B");
    let c = helpers::create_task(&mut ctx, s.project_id, "C");
    let d = helpers::create_task(&mut ctx, s.project_id, "D");

    task_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, None, &b).unwrap();
    set_project(
        &mut ctx,
        UNTRACKED,
        s.project_id,
        ProjectRelationshipField::Tasks,
        &[d, c, a],
    );
    ctx.undo.undo(None).unwrap();

    assert_eq!(project_tasks(&ctx, s.project_id), vec![d, c, a, b]);
}

/// A move that leaves the list as it was has nothing to undo and nothing to
/// say: no entry on the stack, no event.
#[test]
fn test_a_move_that_changes_nothing_leaves_no_entry_and_no_event() {
    let (mut ctx, s) = setup();
    let a = helpers::create_task(&mut ctx, s.project_id, "A");
    let b = helpers::create_task(&mut ctx, s.project_id, "B");
    let entries = ctx.undo.get_stack_size(0);
    drain(&ctx);

    move_tasks(&mut ctx, s.project_id, &[], 0);
    move_tasks(&mut ctx, s.project_id, &[a], 0);

    assert_eq!(project_tasks(&ctx, s.project_id), vec![a, b]);
    assert_eq!(ctx.undo.get_stack_size(0), entries);
    assert_eq!(drain(&ctx).len(), 0);

    move_tasks(&mut ctx, s.project_id, &[b], 0);
    assert_eq!(ctx.undo.get_stack_size(0), entries + 1);
    assert_eq!(
        of(&drain(&ctx), project_updated()),
        vec![(vec![s.project_id], Some(format!("Tasks:{b},{a}")))]
    );
}

/// The redo of a move over a list that is already in the moved order writes
/// the same list, and announces nothing.
#[test]
fn test_redo_of_a_move_already_in_place_sends_nothing() {
    let (mut ctx, s) = setup();
    let a = helpers::create_task(&mut ctx, s.project_id, "A");
    let b = helpers::create_task(&mut ctx, s.project_id, "B");

    move_tasks(&mut ctx, s.project_id, &[b], 0);
    ctx.undo.undo(None).unwrap();
    set_project(
        &mut ctx,
        UNTRACKED,
        s.project_id,
        ProjectRelationshipField::Tasks,
        &[b, a],
    );
    drain(&ctx);

    ctx.undo.redo(None).unwrap();
    assert_eq!(project_tasks(&ctx, s.project_id), vec![b, a]);
    assert_eq!(of(&drain(&ctx), project_updated()), vec![]);
}

// ---------------------------------------------------------------------------
// The undo of an update and of a relationship write
// ---------------------------------------------------------------------------

/// A task is renamed, then removed off the stack. The undo of the rename
/// used to write the old row back, and the task existed again under no
/// project.
#[test]
fn test_undo_update_does_not_bring_back_a_row_removed_since() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "Old");
    let mut renamed: UpdateTaskDto = task_controller::get(&ctx.db, &task)
        .unwrap()
        .unwrap()
        .into();
    renamed.title = "New".into();
    task_controller::update(&ctx.db, &ctx.hub, &mut ctx.undo, None, &renamed).unwrap();
    task_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &task).unwrap();
    drain(&ctx);

    ctx.undo.undo(None).unwrap();
    assert!(task_controller::get(&ctx.db, &task).unwrap().is_none());
    ctx.undo.redo(None).unwrap();
    assert!(task_controller::get(&ctx.db, &task).unwrap().is_none());
    assert_eq!(of(&drain(&ctx), task_updated()), vec![]);
}

/// A task's tags are cleared, then one of the tags is removed off the stack.
/// The undo cannot write the old list, which names a tag that does not exist:
/// it fails and changes nothing, each time it is asked.
#[test]
fn test_a_failed_undo_of_a_relationship_write_fails_again_when_asked_again() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "K");
    let gone = helpers::create_tag(&mut ctx, s.workspace_id, "gone", "#111111");
    let kept = helpers::create_tag(&mut ctx, s.workspace_id, "kept", "#222222");
    set_task(
        &mut ctx,
        None,
        task,
        TaskRelationshipField::Tags,
        &[gone, kept],
    );
    set_task(&mut ctx, None, task, TaskRelationshipField::Tags, &[]);
    tag_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &gone).unwrap();
    let entries = ctx.undo.get_stack_size(0);

    for _ in 0..2 {
        assert!(ctx.undo.undo(None).is_err());
        let tags = task_controller::get(&ctx.db, &task).unwrap().unwrap().tags;
        assert_eq!(tags, Vec::<u64>::new());
        assert_eq!(ctx.undo.get_stack_size(0), entries);
        assert_eq!(ctx.undo.get_redo_stack_size(0), 0);
    }
}

/// The same through the whole-row update.
#[test]
fn test_a_failed_undo_of_an_update_with_relationships_fails_again_when_asked_again() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "K");
    let gone = helpers::create_tag(&mut ctx, s.workspace_id, "gone", "#111111");
    let kept = helpers::create_tag(&mut ctx, s.workspace_id, "kept", "#222222");
    let mut dto = task_controller::get(&ctx.db, &task).unwrap().unwrap();
    dto.tags = vec![gone];
    task_controller::update_with_relationships(&ctx.db, &ctx.hub, &mut ctx.undo, None, &dto)
        .unwrap();
    dto.tags = vec![kept];
    task_controller::update_with_relationships(&ctx.db, &ctx.hub, &mut ctx.undo, None, &dto)
        .unwrap();
    tag_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &gone).unwrap();
    let entries = ctx.undo.get_stack_size(0);

    for _ in 0..2 {
        assert!(ctx.undo.undo(None).is_err());
        let tags = task_controller::get(&ctx.db, &task).unwrap().unwrap().tags;
        assert_eq!(tags, vec![kept]);
        assert_eq!(ctx.undo.get_stack_size(0), entries);
        assert_eq!(ctx.undo.get_redo_stack_size(0), 0);
    }
}

/// A task's tags are cleared, then the task is removed off the stack. The undo
/// of the clearing has no row to give the tags back to: it fails, and no list
/// is written under the id of a task that does not exist.
#[test]
fn test_undo_of_a_relationship_write_on_a_row_removed_since_writes_nothing() {
    let (mut ctx, s) = setup();
    let task = helpers::create_task(&mut ctx, s.project_id, "K");
    let tag = helpers::create_tag(&mut ctx, s.workspace_id, "t", "#111111");
    set_task(&mut ctx, None, task, TaskRelationshipField::Tags, &[tag]);
    set_task(&mut ctx, None, task, TaskRelationshipField::Tags, &[]);
    task_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, UNTRACKED, &task).unwrap();
    drain(&ctx);

    assert!(ctx.undo.undo(None).is_err());
    assert!(task_controller::get(&ctx.db, &task).unwrap().is_none());
    assert_eq!(
        task_controller::get_relationship(&ctx.db, &task, &TaskRelationshipField::Tags).unwrap(),
        Vec::<u64>::new()
    );
    assert!(drain(&ctx).is_empty());
    // An ordinary write is refused the same way.
    assert!(
        task_controller::set_relationship(
            &ctx.db,
            &ctx.hub,
            &mut ctx.undo,
            None,
            &TaskRelationshipDto {
                id: task,
                field: TaskRelationshipField::Tags,
                right_ids: vec![tag],
            },
        )
        .is_err()
    );
}
