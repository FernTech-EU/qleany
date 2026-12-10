//! Rule C51: two types of the mobile bridge must not get the same name.
//!
//! The bridge mirrors an entity enum `E` as `MobileE`, an entity `E` as
//! `MobileEDto` (and three more), and a DTO or DTO enum `X` of feature `f` as
//! `MobileFX`. Gluing names together is not injective, and UniFFI exports one
//! symbol per type name for the whole crate: a manifest that passed the check
//! generated a bridge that failed to build on "symbol `UNIFFI_META_...` is
//! already defined", inside generated code. The check now refuses it and
//! names the two declarations.

use handling_manifest::handling_manifest_controller as controller;
use serde_yml::Value;
mod init;
mod rules_fixture;
use rules_fixture::{Fixture, fields};

/// Renames the entity enum `MemberRole`, which `TeamMember.role` declares and
/// nothing else names.
fn rename_member_role(manifest: &mut Value, enum_name: &str) {
    let role = fields(manifest, "TeamMember")
        .iter_mut()
        .find(|f| f["enum_name"].as_str() == Some("MemberRole"))
        .unwrap();
    role["enum_name"] = Value::from(enum_name);
}

fn features(manifest: &mut Value) -> &mut Vec<Value> {
    manifest["features"].as_sequence_mut().unwrap()
}

/// Adds an enum field to the first DTO of the feature.
fn add_dto_enum(feature: &mut Value, enum_name: &str) {
    let use_case = feature["use_cases"]
        .as_sequence_mut()
        .unwrap()
        .iter_mut()
        .find(|uc| !uc["dto_in"].is_null())
        .unwrap();
    use_case["dto_in"]["fields"]
        .as_sequence_mut()
        .unwrap()
        .push(
            serde_yml::from_str(&format!(
                "name: collides\ntype: enum\nenum_name: {enum_name}\nenum_values: [One, Two]\n"
            ))
            .unwrap(),
        );
}

fn bridge_errors(f: &Fixture) -> Vec<String> {
    controller::check(&f.db, &f.hub)
        .unwrap()
        .critical_errors
        .into_iter()
        .filter(|e| e.starts_with("Mobile bridge:"))
        .collect()
}

#[test]
fn rule_is_listed() {
    assert!(
        controller::get_check_rules()
            .iter()
            .any(|rule| rule.id == "C51" && rule.severity == "critical")
    );
}

#[test]
fn the_example_itself_passes() {
    // It has both mobile flags on, entity enums, and DTO enums in two
    // features, one of them (ProjectStatus) under an entity enum's name:
    // `MobileProjectStatus` and `MobileProjectManagementProjectStatus`.
    let f = Fixture::new(|_| {});
    let errors = controller::check(&f.db, &f.hub).unwrap().critical_errors;
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn an_entity_enum_and_a_feature_dto_enum_with_one_bridge_name_are_refused() {
    // project_management declares the DTO enum ProjectSummary.
    let f = Fixture::new(|m| rename_member_role(m, "ProjectManagementProjectSummary"));
    assert_eq!(
        bridge_errors(&f),
        vec![
            "Mobile bridge: the entity enum 'ProjectManagementProjectSummary' and the \
             enum 'ProjectSummary' of the DTOs of feature 'project_management' would both be \
             generated as 'MobileProjectManagementProjectSummary'; rename one of them, or the \
             bridge does not build"
                .to_string()
        ]
    );
}

#[test]
fn the_dto_enums_of_two_features_with_one_bridge_name_are_refused() {
    // `task` + `ManagementKind` and `task_management` + `Kind`.
    let f = Fixture::new(|m| {
        let features = features(m);
        let mut task = features
            .iter()
            .find(|f| f["name"].as_str() == Some("task_management"))
            .unwrap()
            .clone();
        task["name"] = Value::from("task");
        add_dto_enum(&mut task, "ManagementKind");
        features.push(task);
        let task_management = features
            .iter_mut()
            .find(|f| f["name"].as_str() == Some("task_management"))
            .unwrap();
        add_dto_enum(task_management, "Kind");
    });
    assert_eq!(
        bridge_errors(&f),
        vec![
            "Mobile bridge: the enum 'Kind' of the DTOs of feature 'task_management' and the \
             enum 'ManagementKind' of the DTOs of feature 'task' would both be generated as \
             'MobileTaskManagementKind'; rename one of them, or the bridge does not build"
                .to_string()
        ]
    );
}

#[test]
fn an_entity_enum_named_like_an_entity_dto_or_a_bridge_type_is_refused() {
    let f = Fixture::new(|m| rename_member_role(m, "TaskDto"));
    assert_eq!(
        bridge_errors(&f),
        vec![
            "Mobile bridge: the DTO of entity 'Task' and the entity enum 'TaskDto' would both \
             be generated as 'MobileTaskDto'; rename one of them, or the bridge does not build"
                .to_string()
        ]
    );

    let f = Fixture::new(|m| rename_member_role(m, "EventKind"));
    assert_eq!(
        bridge_errors(&f),
        vec![
            "Mobile bridge: the bridge's own type of that name and the entity enum \
             'EventKind' would both be generated as 'MobileEventKind'; rename one of them, or \
             the bridge does not build"
                .to_string()
        ]
    );
}

#[test]
fn names_that_only_collide_in_the_bridge_pass_without_it() {
    let f = Fixture::new(|m| {
        rename_member_role(m, "ProjectManagementProjectSummary");
        m["ui"]["rust_ios"] = Value::from(false);
        m["ui"]["rust_android"] = Value::from(false);
    });
    let errors = controller::check(&f.db, &f.hub).unwrap().critical_errors;
    assert!(errors.is_empty(), "{errors:?}");
}
