//! Rule C45: what the inner type of a complex enum variant may name.
//!
//! Entity enums are generated in `common::entities`, which every crate depends
//! on. A feature's DTO enums are generated in the feature's own module, which
//! neither `common` nor another feature depends on. A reference across that
//! line used to pass the check and generate a `use common::entities::<Name>`
//! that does not compile, so the check now refuses it and says why.

use handling_manifest::handling_manifest_controller as controller;
use serde_yml::Value;
mod init;
mod rules_fixture;
use rules_fixture::{Fixture, fields};

fn enum_field(name: &str, enum_name: &str, values: &[&str]) -> Value {
    let values: Vec<String> = values.iter().map(|v| format!("{v:?}")).collect();
    serde_yml::from_str(&format!(
        "name: {name}\ntype: enum\nenum_name: {enum_name}\nenum_values: [{}]\n",
        values.join(", ")
    ))
    .unwrap()
}

/// The fields of the DTO named `dto` in the use case's `dto_in` or `dto_out`.
fn dto_fields<'a>(manifest: &'a mut Value, dto: &str) -> &'a mut Vec<Value> {
    manifest["features"]
        .as_sequence_mut()
        .unwrap()
        .iter_mut()
        .flat_map(|f| f["use_cases"].as_sequence_mut().unwrap().iter_mut())
        .flat_map(|uc| {
            let uc = uc.as_mapping_mut().unwrap();
            uc.iter_mut()
                .filter(|(k, _)| matches!(k.as_str(), Some("dto_in") | Some("dto_out")))
                .map(|(_, v)| v)
        })
        .find(|d| d["name"].as_str() == Some(dto))
        .unwrap()["fields"]
        .as_sequence_mut()
        .unwrap()
}

/// The critical errors about the enum `enum_name` of the fixture's field.
fn reference_errors(f: &Fixture, variant: &str) -> Vec<String> {
    controller::check(&f.db, &f.hub)
        .unwrap()
        .critical_errors
        .into_iter()
        .filter(|e| e.contains(&format!("enum variant '{variant}'")))
        .collect()
}

#[test]
fn rule_is_listed() {
    assert!(
        controller::get_check_rules()
            .iter()
            .any(|rule| rule.id == "C45" && rule.severity == "critical")
    );
}

#[test]
fn the_example_itself_passes() {
    // ProjectChange names ProjectStatus (its feature's own DTO enum) and
    // TaskMetadata (an entity enum).
    let f = Fixture::new(|_| {});
    let errors = controller::check(&f.db, &f.hub).unwrap().critical_errors;
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_dto_enum_may_name_an_entity_enum() {
    // MemberRole is declared by the TeamMember entity and by no DTO.
    let f = Fixture::new(|m| {
        dto_fields(m, "TaskSummaryDto").push(enum_field(
            "assignee",
            "Assignee",
            &["Nobody", "Role(MemberRole)"],
        ));
    });
    let errors = reference_errors(&f, "Role");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_dto_enum_may_name_an_enum_a_later_dto_of_its_feature_declares() {
    // CreateProjectDto is the first DTO of project_management; ProjectChange
    // is declared further down, by ProjectStatsResultDto. The order of the
    // DTOs in the manifest must not decide whether the name is known.
    let f = Fixture::new(|m| {
        dto_fields(m, "CreateProjectDto").push(enum_field(
            "origin",
            "ProjectOrigin",
            &["Scratch", "Copy(ProjectChange)"],
        ));
    });
    let errors = reference_errors(&f, "Copy");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_dto_enum_naming_an_enum_of_another_feature_is_refused() {
    // ProjectSummary is declared by project_management's DTOs only;
    // TaskSummaryDto belongs to task_management.
    let f = Fixture::new(|m| {
        dto_fields(m, "TaskSummaryDto").push(enum_field(
            "project",
            "TaskProject",
            &["Unknown", "Summarized(ProjectSummary)"],
        ));
    });
    assert_eq!(
        reference_errors(&f, "Summarized"),
        vec![
            "DTO 'TaskSummaryDto', field 'project': enum variant 'Summarized' references \
             'ProjectSummary', an enum of the DTOs of feature 'project_management': a DTO enum \
             variant may reference an entity, an entity enum or an enum declared by a DTO of \
             its own feature ('task_management'), so declare the enum in a DTO of \
             'task_management' too or make it an entity enum"
                .to_string()
        ]
    );
}

#[test]
fn declaring_the_enum_in_the_feature_too_makes_the_reference_valid() {
    // What the message above suggests. Each feature generates its own enum.
    let f = Fixture::new(|m| {
        let fields = dto_fields(m, "TaskSummaryDto");
        fields.push(enum_field("summary", "ProjectSummary", &["Empty", "Full"]));
        fields.push(enum_field(
            "project",
            "TaskProject",
            &["Unknown", "Summarized(ProjectSummary)"],
        ));
    });
    let errors = reference_errors(&f, "Summarized");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn an_entity_enum_naming_a_dto_enum_is_refused() {
    // `common` does not depend on the feature crates.
    let f = Fixture::new(|m| {
        fields(m, "Task").push(enum_field(
            "origin",
            "TaskOrigin",
            &["Manual", "FromProject(ProjectSummary)"],
        ));
    });
    assert_eq!(
        reference_errors(&f, "FromProject"),
        vec![
            "Entity 'Task', field 'origin': enum variant 'FromProject' references \
             'ProjectSummary', an enum of the DTOs of feature 'project_management': an entity \
             enum variant may reference an entity or an entity enum, not a DTO enum"
                .to_string()
        ]
    );
}

#[test]
fn a_name_nothing_declares_is_an_unknown_type() {
    let f = Fixture::new(|m| {
        dto_fields(m, "TaskSummaryDto").push(enum_field(
            "ghost",
            "Ghost",
            &["Nothing", "Seen(NoSuchType)"],
        ));
    });
    let errors = reference_errors(&f, "Seen");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("references unknown type 'NoSuchType'"));
}

/// The warnings about a variant naming an enum declared on both sides.
fn shadow_warnings(f: &Fixture) -> Vec<String> {
    controller::check(&f.db, &f.hub)
        .unwrap()
        .warnings
        .into_iter()
        .filter(|w| w.contains("is both an entity enum"))
        .collect()
}

/// Gives the DTO enum `enum_name` of project_management other values, in
/// every DTO field declaring it (rule C50 wants them equal).
fn set_dto_enum_values(manifest: &mut Value, enum_name: &str, values: &[&str]) {
    for dto in ["CreateProjectDto", "ProjectStatsResultDto"] {
        for field in dto_fields(manifest, dto)
            .iter_mut()
            .filter(|f| f["enum_name"].as_str() == Some(enum_name))
        {
            field["enum_values"] = values.iter().map(|v| Value::from(*v)).collect();
        }
    }
}

#[test]
fn the_shadowing_rule_is_listed() {
    assert!(
        controller::get_check_rules()
            .iter()
            .any(|rule| rule.id == "W08" && rule.severity == "warning")
    );
}

/// A name declared as an entity enum and as an enum of the feature's DTOs
/// means the feature's enum in a variant of that feature. The example does
/// it: `ProjectStatus` is declared by the `Project` entity and by
/// project_management's DTOs, and `ProjectChange` names it. With the same
/// values on both sides there is nothing to tell.
#[test]
fn a_name_declared_on_both_sides_with_the_same_values_is_accepted_silently() {
    let f = Fixture::new(|_| {});
    let report = controller::check(&f.db, &f.hub).unwrap();
    assert!(
        report.critical_errors.is_empty(),
        "{:?}",
        report.critical_errors
    );
    assert_eq!(shadow_warnings(&f), Vec::<String>::new());
}

/// With other values the reference still means the feature's enum, and the
/// check says so: the author may have meant the entity's.
#[test]
fn a_name_declared_on_both_sides_with_other_values_is_reported() {
    let f = Fixture::new(|m| set_dto_enum_values(m, "ProjectStatus", &["Draft", "Final"]));
    let report = controller::check(&f.db, &f.hub).unwrap();
    assert!(
        report.critical_errors.is_empty(),
        "{:?}",
        report.critical_errors
    );
    let entity = "Entity 'Project', field 'status'";
    let dto = "Feature 'project_management', DTO 'CreateProjectDto', field 'initial_status'";
    let warning = |variant: &str| {
        format!(
            "DTO 'ProjectStatsResultDto', field 'last_change': enum variant '{variant}' \
             references 'ProjectStatus', which is both an entity enum ({entity}) and, with \
             other values, an enum of the DTOs of feature 'project_management' ({dto}); the \
             feature's enum is the one used"
        )
    };
    assert_eq!(
        shadow_warnings(&f),
        vec![warning("StatusMoved"), warning("Reviewed")]
    );
}

/// Two enums of one name with other values are not a problem in themselves:
/// each is generated in its own module. Only a reference is worth a word.
#[test]
fn a_name_declared_on_both_sides_that_no_variant_names_is_not_reported() {
    // TaskDifficulty: an entity enum, and an enum of ProjectStatsResultDto.
    let f = Fixture::new(|m| set_dto_enum_values(m, "TaskDifficulty", &["Low", "High"]));
    let report = controller::check(&f.db, &f.hub).unwrap();
    assert!(
        report.critical_errors.is_empty(),
        "{:?}",
        report.critical_errors
    );
    assert_eq!(shadow_warnings(&f), Vec::<String>::new());
}
