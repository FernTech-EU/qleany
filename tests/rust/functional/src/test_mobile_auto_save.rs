// The mobile bridge's auto-save listener fires on mutations of saved data.
//
// `System` is declared `transient: true` in the example manifest: its rows
// are session state the application does not save, so creating, updating or
// removing one must not ask for a save. Before the option existed every
// entity counted, and a search filling its result rows asked for a save of a
// document that had not changed.

use frontend::flat_event::{FlatEventKind, is_mutation};
use mobile_bridge::events::MobileAutoSaveListener;
use mobile_bridge::system_commands::MobileCreateSystemDto;
use mobile_bridge::tag_commands::MobileCreateTagDto;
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

struct Recorder(Arc<Mutex<Vec<MobileEventKind>>>);

impl MobileEventListener for Recorder {
    fn on_event(&self, event: MobileEvent) {
        self.0.lock().unwrap().push(event.kind);
    }
}

fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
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
    }
    for kind in [
        FlatEventKind::TagCreated,
        FlatEventKind::TagUpdated,
        FlatEventKind::TagRemoved,
        // Not undoable, and still saved: `undoable` does not decide this.
        FlatEventKind::RootUpdated,
    ] {
        assert!(is_mutation(&kind), "{kind:?} is a mutation");
    }
}

#[test]
fn test_auto_save_listener_ignores_a_transient_entity() {
    let backend = MobileBackend::new();
    let saves = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(Mutex::new(Vec::new()));
    backend.set_auto_save_listener(Box::new(CountingSaver(Arc::clone(&saves))));
    backend.set_event_listener(Box::new(Recorder(Arc::clone(&events))));
    let seen = |kind: MobileEventKind| {
        let events = Arc::clone(&events);
        move || events.lock().unwrap().contains(&kind)
    };

    // The whole life of a transient row: created, updated, removed.
    let system = backend
        .create_orphan_system(MobileCreateSystemDto {
            name: "session".to_string(),
            favorite_projects: vec![],
            pinned_tags: vec![],
        })
        .unwrap();
    let mut renamed = system.clone();
    renamed.name = "session, renamed".to_string();
    backend.update_system(renamed).unwrap();
    backend.remove_system(system.id).unwrap();
    wait_for("SystemRemoved", seen(MobileEventKind::SystemRemoved));

    // Events are dispatched in order on one thread, so the two events before
    // this one have been through the saver already if they were going to be.
    let recorded = events.lock().unwrap().clone();
    assert!(recorded.contains(&MobileEventKind::SystemCreated));
    assert!(recorded.contains(&MobileEventKind::SystemUpdated));
    assert_eq!(
        saves.load(Ordering::SeqCst),
        0,
        "a transient entity asked for a save; events so far: {recorded:?}"
    );

    // A saved entity still asks for one.
    backend
        .create_orphan_tag(
            None,
            MobileCreateTagDto {
                name: "urgent".to_string(),
                color: "#ff0000".to_string(),
            },
        )
        .unwrap();
    wait_for("the save request of TagCreated", || {
        saves.load(Ordering::SeqCst) > 0
    });

    backend.shutdown();
}
