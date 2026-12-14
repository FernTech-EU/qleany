// Functional tests for the generated Rust project.
// Each test module mirrors the equivalent C++/Qt functional test suite.

#[cfg(test)]
mod helpers;

#[cfg(test)]
mod test_root_controller;

#[cfg(test)]
mod test_tag_controller;

#[cfg(test)]
mod test_task_controller;

#[cfg(test)]
mod test_project_list_fields;

#[cfg(test)]
mod test_undo_redo;

#[cfg(test)]
mod test_long_operation;

#[cfg(test)]
mod test_mobile_auto_save;

#[cfg(test)]
mod test_project_controller;

#[cfg(test)]
mod test_system_controller;

#[cfg(test)]
mod test_team_member_controller;

#[cfg(test)]
mod test_category_controller;

#[cfg(test)]
mod test_workspace_controller;

#[cfg(test)]
mod test_project_settings_controller;

#[cfg(test)]
mod test_comment_controller;

#[cfg(test)]
mod test_feature_use_cases;

#[cfg(test)]
mod test_relationship_constraints;

#[cfg(test)]
mod alloc_counter;

#[cfg(test)]
mod test_relationship_index;

#[cfg(test)]
mod test_relationship_scaling;

#[cfg(test)]
mod test_relationship_events;

#[cfg(test)]
mod test_restore_validity;

#[cfg(test)]
mod test_ordered_list_scenarios;

#[cfg(test)]
mod test_relationship_targets;

#[cfg(test)]
mod test_no_op_writes;
