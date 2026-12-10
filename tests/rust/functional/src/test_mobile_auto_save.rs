// The mobile bridge's auto-save listener fires on mutations of saved data.
//
// `System` is declared `transient: true` in the example manifest: its rows
// are session state the application does not save, so creating, updating or
// removing one must not ask for a save. Before the option existed every
// entity counted, and a search filling its result rows asked for a save of a
// document that had not changed.
//
// A transient row seldom lives alone. In the example a saved `Root` owns its
// `System`, and a saved `Workspace` points at one (`active_system`). Creating
// or removing the row, or setting the reference, also emits the saved
// entity's `Updated`, for its relationship list, with the field in `data`.
// That event is not a mutation of saved data either: the decision is taken on
// the whole event, not on its kind.

use frontend::FlatEvent;
use frontend::flat_event::{FlatEventKind, is_mutation, is_mutation_event};
use mobile_bridge::events::MobileAutoSaveListener;
use mobile_bridge::root_commands::MobileCreateRootDto;
use mobile_bridge::system_commands::MobileCreateSystemDto;
use mobile_bridge::tag_commands::MobileCreateTagDto;
use mobile_bridge::workspace_commands::{
    MobileCreateWorkspaceDto, MobileWorkspaceRelationshipDto, MobileWorkspaceRelationshipField,
};
use mobile_bridge::{MobileBackend, MobileEvent, MobileEventKind, MobileEventListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct CountingSaver(Arc<AtomicUsize>);

impl MobileAutoSaveListener for CountingSaver {
    fn on_save_needed(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

struct Recorder(Arc<Mutex<Vec<MobileEvent>>>);

impl MobileEventListener for Recorder {
    fn on_event(&self, event: MobileEvent) {
        self.0.lock().unwrap().push(event);
    }
}

/// A backend with both listeners set, and what they have seen.
struct Watched {
    backend: Arc<MobileBackend>,
    saves: Arc<AtomicUsize>,
    events: Arc<Mutex<Vec<MobileEvent>>>,
}

impl Watched {
    fn new() -> Self {
        let backend = MobileBackend::new();
        let saves = Arc::new(AtomicUsize::new(0));
        let events = Arc::new(Mutex::new(Vec::new()));
        backend.set_auto_save_listener(Box::new(CountingSaver(Arc::clone(&saves))));
        backend.set_event_listener(Box::new(Recorder(Arc::clone(&events))));
        Watched {
            backend,
            saves,
            events,
        }
    }

    fn saves(&self) -> usize {
        self.saves.load(Ordering::SeqCst)
    }

    /// How many events of this kind, with `data` starting this way, were
    /// dispatched so far.
    fn count(&self, kind: MobileEventKind, data_prefix: Option<&str>) -> usize {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| {
                event.kind == kind
                    && match (data_prefix, event.data.as_deref()) {
                        (None, _) => true,
                        (Some(prefix), Some(data)) => data.starts_with(prefix),
                        (Some(_), None) => false,
                    }
            })
            .count()
    }

    /// Waits until `count` such events were dispatched. Events go through the
    /// two listeners in order on one thread, and the saver is called before
    /// the lock they share is released, so once the event that follows is
    /// recorded, every earlier one has been through the saver if it was going
    /// to be.
    fn wait_for(&self, count: usize, kind: MobileEventKind, data_prefix: Option<&str>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.count(kind.clone(), data_prefix) < count {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {count} x {kind:?} {data_prefix:?}; events: {:?}",
                self.events.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Dispatches one more event, of a saved entity, and waits until it has
    /// been through the saver: everything dispatched before it has then been
    /// too. The marker is an undoable creation, so its `TagCreated` is
    /// followed by an `UndoStackChanged`; once that one is recorded, the
    /// marker's own save is counted. Waiting for the count of saves to move
    /// would not do: a save still on its way from an earlier event moves it.
    fn flush(&self) {
        let marker = self
            .backend
            .create_orphan_tag(
                None,
                MobileCreateTagDto {
                    name: "marker".to_string(),
                    color: "#000000".to_string(),
                },
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            {
                let events = self.events.lock().unwrap();
                let recorded = events.iter().position(|event| {
                    event.kind == MobileEventKind::TagCreated && event.ids == [marker.id]
                });
                if recorded.is_some_and(|at| events.len() > at + 1) {
                    break;
                }
            }
            assert!(Instant::now() < deadline, "the marker was not dispatched");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn describe(&self) -> String {
        format!("{:?}", self.events.lock().unwrap())
    }
}

fn system_dto(name: &str) -> MobileCreateSystemDto {
    MobileCreateSystemDto {
        name: name.to_string(),
        favorite_projects: vec![],
        pinned_tags: vec![],
    }
}

fn flat(kind: FlatEventKind, data: Option<&str>) -> FlatEvent {
    FlatEvent {
        kind,
        ids: vec![1],
        data: data.map(str::to_string),
    }
}

#[test]
fn test_is_mutation_leaves_out_a_transient_entity() {
    for kind in [
        FlatEventKind::SystemCreated,
        FlatEventKind::SystemUpdated,
        FlatEventKind::SystemRemoved,
    ] {
        assert!(!is_mutation(&kind), "{kind:?} is not a mutation");
        assert!(!is_mutation_event(&flat(kind, None)));
    }
    for kind in [
        FlatEventKind::TagCreated,
        FlatEventKind::TagUpdated,
        FlatEventKind::TagRemoved,
        // Not undoable, and still saved: `undoable` does not decide this.
        FlatEventKind::RootUpdated,
    ] {
        assert!(is_mutation(&kind), "{kind:?} is a mutation");
        assert!(is_mutation_event(&flat(kind, None)));
    }
}

#[test]
fn test_is_mutation_event_leaves_out_a_relationship_toward_a_transient_entity() {
    // Root.system and Workspace.active_system list System rows.
    for (kind, data) in [
        (FlatEventKind::RootUpdated, "System:7"),
        (FlatEventKind::RootUpdated, "System:"),
        (FlatEventKind::WorkspaceUpdated, "ActiveSystem:7"),
    ] {
        assert!(
            !is_mutation_event(&flat(kind.clone(), Some(data))),
            "{kind:?} {data:?} changes no saved data"
        );
        // The kind alone cannot tell.
        assert!(is_mutation(&kind));
    }
    // Their other relationships list saved rows.
    for (kind, data) in [
        (FlatEventKind::RootUpdated, "Workspace:3"),
        (FlatEventKind::WorkspaceUpdated, "Tags:4,5"),
        (FlatEventKind::WorkspaceUpdated, "SelectedTags:"),
        // The same field name on another entity is another field.
        (FlatEventKind::ProjectUpdated, "System:7"),
    ] {
        assert!(
            is_mutation_event(&flat(kind.clone(), Some(data))),
            "{kind:?} {data:?} changes saved data"
        );
    }
}

#[test]
fn test_auto_save_listener_ignores_a_transient_entity() {
    let w = Watched::new();

    // The whole life of a transient row on its own: created, updated, removed.
    let system = w
        .backend
        .create_orphan_system(system_dto("session"))
        .unwrap();
    let mut renamed = system.clone();
    renamed.name = "session, renamed".to_string();
    w.backend.update_system(renamed).unwrap();
    w.backend.remove_system(system.id).unwrap();
    w.wait_for(1, MobileEventKind::SystemRemoved, None);
    assert_eq!(w.count(MobileEventKind::SystemCreated, None), 1);
    assert_eq!(w.count(MobileEventKind::SystemUpdated, None), 1);
    assert_eq!(
        w.saves(),
        0,
        "a transient entity asked for a save; events: {}",
        w.describe()
    );

    // A saved entity still asks for one.
    w.flush();
    assert_eq!(w.saves(), 1);

    w.backend.shutdown();
}

/// The case of search results kept under a saved root: `Root`, saved, owns
/// its `System`, transient. Creating the row under its owner and removing it
/// each emit a `RootUpdated` for the owner's list.
#[test]
fn test_auto_save_listener_ignores_a_transient_row_owned_by_a_saved_entity() {
    let w = Watched::new();

    let root = w
        .backend
        .create_orphan_root(MobileCreateRootDto {
            workspace: None,
            system: None,
        })
        .unwrap();
    w.flush();
    assert_eq!(w.saves(), 2, "RootCreated and the marker");

    let system = w
        .backend
        .create_system(system_dto("results"), root.id, -1)
        .unwrap();
    let mut renamed = system.clone();
    renamed.name = "results, refined".to_string();
    w.backend.update_system(renamed).unwrap();
    w.backend.remove_system(system.id).unwrap();
    w.flush();

    // The owner did report its list, on the creation and on the removal.
    assert_eq!(
        w.count(MobileEventKind::RootUpdated, Some("System:")),
        2,
        "{}",
        w.describe()
    );
    assert_eq!(w.count(MobileEventKind::SystemCreated, None), 1);
    assert_eq!(w.count(MobileEventKind::SystemRemoved, None), 1);
    assert_eq!(
        w.saves(),
        3,
        "only the second marker asks for a save; events: {}",
        w.describe()
    );

    // A change to the owner itself is a mutation.
    w.backend.update_root(root).unwrap();
    w.wait_for(3, MobileEventKind::RootUpdated, None);
    w.flush();
    assert_eq!(w.saves(), 5, "RootUpdated and the marker");

    w.backend.shutdown();
}

/// A saved entity pointing at a transient row without owning it:
/// `Workspace.active_system`.
#[test]
fn test_auto_save_listener_ignores_a_weak_reference_to_a_transient_row() {
    let w = Watched::new();

    let workspace = w
        .backend
        .create_orphan_workspace(
            None,
            MobileCreateWorkspaceDto {
                projects: vec![],
                categories: vec![],
                tags: vec![],
                selected_tags: vec![],
                featured_tags: vec![],
                team_members: vec![],
                active_system: None,
            },
        )
        .unwrap();
    let system = w
        .backend
        .create_orphan_system(system_dto("session"))
        .unwrap();
    w.flush();
    assert_eq!(w.saves(), 2, "WorkspaceCreated and the marker");

    let point_at = |right_ids: Vec<u64>| {
        w.backend
            .set_workspace_relationship(
                None,
                MobileWorkspaceRelationshipDto {
                    id: workspace.id,
                    field: MobileWorkspaceRelationshipField::ActiveSystem,
                    right_ids,
                },
            )
            .unwrap()
    };
    point_at(vec![system.id]);
    point_at(vec![]);
    w.flush();
    assert_eq!(
        w.count(MobileEventKind::WorkspaceUpdated, Some("ActiveSystem:")),
        2,
        "{}",
        w.describe()
    );
    assert_eq!(
        w.saves(),
        3,
        "only the second marker asks for a save; events: {}",
        w.describe()
    );

    // The same call on a relationship toward saved rows is a mutation.
    let tag = w
        .backend
        .create_orphan_tag(
            None,
            MobileCreateTagDto {
                name: "urgent".to_string(),
                color: "#ff0000".to_string(),
            },
        )
        .unwrap();
    w.backend
        .set_workspace_relationship(
            None,
            MobileWorkspaceRelationshipDto {
                id: workspace.id,
                field: MobileWorkspaceRelationshipField::SelectedTags,
                right_ids: vec![tag.id],
            },
        )
        .unwrap();
    w.wait_for(1, MobileEventKind::WorkspaceUpdated, Some("SelectedTags:"));
    w.flush();
    assert_eq!(
        w.saves(),
        6,
        "TagCreated, WorkspaceUpdated and the marker; events: {}",
        w.describe()
    );

    w.backend.shutdown();
}

/// `update_<entity>_with_relationships` writes a row and its relationships in
/// one call. It used to announce a plain `Updated`, without `data`, whatever
/// had changed, so pointing a saved row at a transient one through it asked
/// for a save where `set_<entity>_relationship` did not. When only
/// relationships change it now announces each of them, as the setter does.
#[test]
fn test_auto_save_listener_ignores_an_update_that_only_changes_a_transient_relationship() {
    use mobile_bridge::task_commands::MobileTaskDifficulty;
    use mobile_bridge::team_member_commands::{MobileCreateTeamMemberDto, MobileMemberRole};

    let w = Watched::new();
    let workspace = w
        .backend
        .create_orphan_workspace(
            None,
            MobileCreateWorkspaceDto {
                projects: vec![],
                categories: vec![],
                tags: vec![],
                selected_tags: vec![],
                featured_tags: vec![],
                team_members: vec![],
                active_system: None,
            },
        )
        .unwrap();
    let system = w
        .backend
        .create_orphan_system(system_dto("session"))
        .unwrap();
    let tag = w
        .backend
        .create_orphan_tag(
            None,
            MobileCreateTagDto {
                name: "urgent".to_string(),
                color: "#ff0000".to_string(),
            },
        )
        .unwrap();
    w.flush();
    assert_eq!(w.saves(), 3, "WorkspaceCreated, TagCreated and the marker");

    // Only the reference to the transient row changes, then changes back
    // when the update is undone.
    let mut pointing = workspace.clone();
    pointing.active_system = Some(system.id);
    let updated = w
        .backend
        .update_workspace_with_relationships(None, pointing)
        .unwrap();
    assert_eq!(updated.active_system, Some(system.id));
    w.backend.undo(None).unwrap();
    w.flush();
    assert_eq!(
        w.count(MobileEventKind::WorkspaceUpdated, Some("ActiveSystem:")),
        2,
        "{}",
        w.describe()
    );
    assert_eq!(
        w.count(MobileEventKind::WorkspaceUpdated, None),
        2,
        "nothing else was announced for the workspace: {}",
        w.describe()
    );
    assert_eq!(
        w.saves(),
        4,
        "only the second marker asks for a save; events: {}",
        w.describe()
    );

    // A relationship toward saved rows changed in the same call asks for one.
    let mut both = workspace.clone();
    both.active_system = Some(system.id);
    both.selected_tags = vec![tag.id];
    w.backend
        .update_workspace_with_relationships(None, both)
        .unwrap();
    w.flush();
    assert_eq!(
        w.count(MobileEventKind::WorkspaceUpdated, Some("ActiveSystem:")),
        3
    );
    assert_eq!(
        w.count(MobileEventKind::WorkspaceUpdated, Some("SelectedTags:")),
        1,
        "{}",
        w.describe()
    );
    assert_eq!(
        w.saves(),
        6,
        "the selected tags and the marker; events: {}",
        w.describe()
    );

    // A field of the row itself: a plain `Updated`, as before.
    let member = w
        .backend
        .create_orphan_team_member(
            None,
            MobileCreateTeamMemberDto {
                name: "Ada".to_string(),
                email: "ada@example.org".to_string(),
                role: MobileMemberRole::Developer,
                preferred_difficulty: MobileTaskDifficulty::Easy,
                department: None,
            },
        )
        .unwrap();
    let mut renamed = member.clone();
    renamed.name = "Ada L.".to_string();
    w.backend
        .update_team_member_with_relationships(None, renamed)
        .unwrap();
    w.flush();
    assert_eq!(w.count(MobileEventKind::TeamMemberUpdated, None), 1);
    assert_eq!(
        w.count(MobileEventKind::TeamMemberUpdated, Some("")),
        0,
        "a change to the row is announced without a field: {}",
        w.describe()
    );
    assert_eq!(
        w.saves(),
        9,
        "TeamMemberCreated, TeamMemberUpdated and the marker; events: {}",
        w.describe()
    );

    w.backend.shutdown();
}
