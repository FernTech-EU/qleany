// The scenarios of tests/shared/ordered_list_scenarios.json, which the C++/Qt
// functional suite runs too (TestUndoRedo::testSharedOrderedListScenarios):
// the two languages must give the same list after every step.

use crate::helpers::{self, TestContext};
use direct_access::*;
use serde_json::Value;
use std::collections::HashMap;

const SCENARIOS: &str = include_str!("../../../shared/ordered_list_scenarios.json");

/// One scenario's state: the project, the tasks by name, and the two stacks.
struct Run {
    ctx: TestContext,
    project: u64,
    tested: u64,
    other: u64,
    ids: HashMap<String, u64>,
}

impl Run {
    fn new(initial: &[String]) -> Self {
        let mut ctx = TestContext::new();
        let scaffold = helpers::create_scaffold(&mut ctx);
        let tested = ctx.undo.create_new_stack();
        let other = ctx.undo.create_new_stack();
        let mut ids = HashMap::new();
        for name in initial {
            ids.insert(
                name.clone(),
                helpers::create_task(&mut ctx, scaffold.project_id, name),
            );
        }
        ctx.undo.clear_all_stacks();
        Run {
            ctx,
            project: scaffold.project_id,
            tested,
            other,
            ids,
        }
    }

    fn id(&self, name: &str) -> u64 {
        *self
            .ids
            .get(name)
            .unwrap_or_else(|| panic!("no task named {name}"))
    }

    fn ids_of(&self, names: &Value) -> Vec<u64> {
        names
            .as_array()
            .expect("a list of names")
            .iter()
            .map(|n| self.id(n.as_str().expect("a name")))
            .collect()
    }

    fn names(&self) -> Vec<String> {
        let by_id: HashMap<u64, &String> = self.ids.iter().map(|(n, id)| (*id, n)).collect();
        project_controller::get_relationship(
            &self.ctx.db,
            &self.project,
            &ProjectRelationshipField::Tasks,
        )
        .unwrap()
        .iter()
        .map(|id| {
            by_id
                .get(id)
                .map_or_else(|| format!("?{id}"), |n| (*n).clone())
        })
        .collect()
    }

    fn remove(&mut self, stack: u64, items: &Value) -> anyhow::Result<()> {
        let ids = self.ids_of(items);
        task_controller::remove_multi(
            &self.ctx.db,
            &self.ctx.hub,
            &mut self.ctx.undo,
            Some(stack),
            &ids,
        )
    }

    fn move_items(&mut self, stack: u64, items: &Value, to: i64) -> anyhow::Result<()> {
        let ids = self.ids_of(items);
        project_controller::move_relationship(
            &self.ctx.db,
            &self.ctx.hub,
            &mut self.ctx.undo,
            Some(stack),
            &self.project,
            &ProjectRelationshipField::Tasks,
            &ids,
            i32::try_from(to).expect("an index"),
        )
        .map(|_| ())
    }

    fn step(&mut self, step: &Value) -> anyhow::Result<()> {
        let op = step["op"].as_str().expect("an op");
        match op {
            "remove" => self.remove(self.tested, &step["items"]),
            "move" => self.move_items(
                self.tested,
                &step["items"],
                step["to"].as_i64().expect("to"),
            ),
            "undo" => self.ctx.undo.undo(Some(self.tested)),
            "redo" => self.ctx.undo.redo(Some(self.tested)),
            "other_add" => {
                let name = step["item"].as_str().expect("an item").to_string();
                let dto = CreateTaskDto {
                    title: name.clone(),
                    ..Default::default()
                };
                let at = i32::try_from(step["at"].as_i64().expect("at")).expect("an index");
                let task = task_controller::create(
                    &self.ctx.db,
                    &self.ctx.hub,
                    &mut self.ctx.undo,
                    Some(self.other),
                    &dto,
                    self.project,
                    at,
                )?;
                self.ids.insert(name, task.id);
                Ok(())
            }
            "other_remove" => self.remove(self.other, &step["items"]),
            "other_move" => {
                self.move_items(self.other, &step["items"], step["to"].as_i64().expect("to"))
            }
            "other_set" => {
                let ids = self.ids_of(&step["list"]);
                project_controller::set_relationship(
                    &self.ctx.db,
                    &self.ctx.hub,
                    &mut self.ctx.undo,
                    Some(self.other),
                    &ProjectRelationshipDto {
                        id: self.project,
                        field: ProjectRelationshipField::Tasks,
                        right_ids: ids,
                    },
                )
            }
            "expect" => {
                let expected: Vec<String> = step["list"]
                    .as_array()
                    .expect("a list")
                    .iter()
                    .map(|n| n.as_str().expect("a name").to_string())
                    .collect();
                let found = self.names();
                if found == expected {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!("expected {expected:?}, found {found:?}"))
                }
            }
            other => panic!("unknown op {other}"),
        }
    }
}

#[test]
fn test_shared_ordered_list_scenarios() {
    let file: Value = serde_json::from_str(SCENARIOS).expect("the scenario file is JSON");
    let scenarios = file["scenarios"].as_array().expect("a list of scenarios");
    assert!(!scenarios.is_empty());
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().expect("a name");
        let initial: Vec<String> = scenario["initial"]
            .as_array()
            .expect("initial")
            .iter()
            .map(|n| n.as_str().expect("a name").to_string())
            .collect();
        let mut run = Run::new(&initial);
        for (index, step) in scenario["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .enumerate()
        {
            if let Err(e) = run.step(step) {
                failures.push(format!("{name}, step {index} ({step}): {e}"));
                break;
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ---------------------------------------------------------------------------
// Undo and redo of a move are inverses, whatever another stack does
// ---------------------------------------------------------------------------
//
// The invariant: on the list as it is, an undo followed at once by a redo of
// the same entry gives back the list they started from, and so does a redo
// followed at once by an undo; neither drops an id nor writes one twice. In
// between, another stack adds, removes and moves items at random. The C++/Qt
// suite checks the same (TestUndoRedo::testMoveUndoRedoAreInverses).

/// xorshift64*: a small generator with a fixed seed, so a failure replays.
struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % bound.max(1)
    }

    /// Between one and three distinct items of `list`, in a random order.
    fn some_of(&mut self, list: &[u64]) -> Vec<u64> {
        let mut pool = list.to_vec();
        let mut picked = Vec::new();
        for _ in 0..=self.below(3).min(pool.len().saturating_sub(1)) {
            picked.push(pool.remove(self.below(pool.len())));
        }
        picked
    }
}

fn tasks_of(ctx: &TestContext, project: u64) -> Vec<u64> {
    project_controller::get_relationship(&ctx.db, &project, &ProjectRelationshipField::Tasks)
        .unwrap()
}

fn move_on(ctx: &mut TestContext, stack: u64, project: u64, ids: &[u64], to: usize) {
    project_controller::move_relationship(
        &ctx.db,
        &ctx.hub,
        &mut ctx.undo,
        Some(stack),
        &project,
        &ProjectRelationshipField::Tasks,
        ids,
        i32::try_from(to).unwrap(),
    )
    .unwrap();
}

#[test]
fn test_move_undo_and_redo_are_inverses_whatever_another_stack_does() {
    for seed in 1..=200u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut ctx = TestContext::new();
        let scaffold = helpers::create_scaffold(&mut ctx);
        let project = scaffold.project_id;
        let tested = ctx.undo.create_new_stack();
        let other = ctx.undo.create_new_stack();
        let mut alive: Vec<u64> = (0..3 + rng.below(4))
            .map(|i| helpers::create_task(&mut ctx, project, &format!("t{i}")))
            .collect();
        ctx.undo.clear_all_stacks();
        let mut created = alive.len();

        for step in 0..25 {
            let list = tasks_of(&ctx, project);
            let context = format!("seed {seed}, step {step}");
            match rng.below(7) {
                0 | 1 if !list.is_empty() => {
                    let ids = rng.some_of(&list);
                    let to = rng.below(list.len() + 1);
                    move_on(&mut ctx, tested, project, &ids, to);
                }
                2 => ctx.undo.undo(Some(tested)).unwrap(),
                3 => ctx.undo.redo(Some(tested)).unwrap(),
                4 => {
                    let dto = CreateTaskDto {
                        title: format!("t{created}"),
                        ..Default::default()
                    };
                    created += 1;
                    let at = i32::try_from(rng.below(list.len() + 1)).unwrap();
                    let task = task_controller::create(
                        &ctx.db,
                        &ctx.hub,
                        &mut ctx.undo,
                        Some(other),
                        &dto,
                        project,
                        at,
                    )
                    .unwrap();
                    alive.push(task.id);
                }
                5 if !list.is_empty() => {
                    let gone = list[rng.below(list.len())];
                    task_controller::remove(&ctx.db, &ctx.hub, &mut ctx.undo, Some(other), &gone)
                        .unwrap();
                    alive.retain(|id| *id != gone);
                }
                _ if !list.is_empty() => {
                    let ids = rng.some_of(&list);
                    let to = rng.below(list.len() + 1);
                    move_on(&mut ctx, other, project, &ids, to);
                }
                _ => {}
            }

            let start = tasks_of(&ctx, project);
            let mut sorted = start.clone();
            sorted.sort_unstable();
            let mut expected = alive.clone();
            expected.sort_unstable();
            assert_eq!(sorted, expected, "{context}: the list holds each task once");

            if ctx.undo.can_undo(Some(tested)) {
                ctx.undo.undo(Some(tested)).unwrap();
                ctx.undo.redo(Some(tested)).unwrap();
                assert_eq!(tasks_of(&ctx, project), start, "{context}: undo then redo");
            }
            if ctx.undo.can_redo(Some(tested)) {
                ctx.undo.redo(Some(tested)).unwrap();
                ctx.undo.undo(Some(tested)).unwrap();
                assert_eq!(tasks_of(&ctx, project), start, "{context}: redo then undo");
            }
        }
    }
}
