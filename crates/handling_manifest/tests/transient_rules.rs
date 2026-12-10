//! The `transient` entity option: it survives a load and a save, and rule W07
//! warns when it is combined with a flag it contradicts.

use handling_manifest::{SaveDto, handling_manifest_controller as controller};
use serde_yml::Value;
mod init;
mod rules_fixture;
use rules_fixture::Fixture;

fn entity<'a>(manifest: &'a mut Value, name: &str) -> &'a mut Value {
    manifest["entities"]
        .as_sequence_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["name"].as_str() == Some(name))
        .unwrap()
}

fn transient_warnings(f: &Fixture) -> Vec<String> {
    controller::check(&f.db, &f.hub)
        .unwrap()
        .warnings
        .into_iter()
        .filter(|w| w.contains("is transient"))
        .collect()
}

#[test]
fn rule_is_listed() {
    assert!(
        controller::get_check_rules()
            .iter()
            .any(|rule| rule.id == "W07" && rule.severity == "warning")
    );
}

#[test]
fn a_transient_entity_that_is_neither_undoable_nor_abstract_passes() {
    let f = Fixture::new(|m| {
        let system = entity(m, "System");
        assert_eq!(system["undoable"].as_bool(), Some(false));
        system["transient"] = Value::Bool(true);
    });
    let report = controller::check(&f.db, &f.hub).unwrap();
    assert!(
        report.critical_errors.is_empty(),
        "{:?}",
        report.critical_errors
    );
    assert!(transient_warnings(&f).is_empty());
}

#[test]
fn a_transient_undoable_entity_is_warned_about() {
    let f = Fixture::new(|m| {
        let tag = entity(m, "Tag");
        assert_eq!(tag["undoable"].as_bool(), Some(true));
        tag["transient"] = Value::Bool(true);
    });
    assert_eq!(
        transient_warnings(&f),
        vec![
            "Entity 'Tag' is transient and undoable: its rows are not saved, \
             so their edits should not enter an undo history"
                .to_string()
        ]
    );
}

#[test]
fn a_transient_heritage_only_entity_is_warned_about() {
    let f = Fixture::new(|m| {
        let base = entity(m, "EntityBase");
        assert_eq!(base["only_for_heritage"].as_bool(), Some(true));
        base["transient"] = Value::Bool(true);
    });
    let warnings = transient_warnings(&f);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].starts_with("Entity 'EntityBase' is transient and only_for_heritage"));
}

/// The flag is written back only where it is set, so a manifest without it is
/// saved unchanged.
#[test]
fn transient_survives_a_save_and_is_omitted_when_false() {
    let f = Fixture::new(|m| {
        entity(m, "System")["transient"] = Value::Bool(true);
    });
    let saved = std::env::temp_dir().join(format!(
        "qleany-transient-saved-{}.yaml",
        std::process::id()
    ));
    controller::save(
        &f.db,
        &f.hub,
        &SaveDto {
            manifest_path: saved.to_string_lossy().into_owned(),
        },
    )
    .unwrap();
    let mut manifest: Value =
        serde_yml::from_str(&std::fs::read_to_string(&saved).unwrap()).unwrap();
    let _ = std::fs::remove_file(&saved);

    assert_eq!(
        entity(&mut manifest, "System")["transient"].as_bool(),
        Some(true)
    );
    assert!(entity(&mut manifest, "Root").get("transient").is_none());
}

#[test]
fn a_transient_entity_that_is_heritage_only_and_undoable_gets_both_warnings() {
    let f = Fixture::new(|m| {
        let base = entity(m, "EntityBase");
        base["transient"] = Value::Bool(true);
        base["undoable"] = Value::Bool(true);
    });
    let warnings = transient_warnings(&f);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with("Entity 'EntityBase' is transient and only_for_heritage"))
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with("Entity 'EntityBase' is transient and undoable"))
    );
}
