// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.
//
// Critical-path method: forward pass (early start/finish), backward pass (late
// start/finish, float), critical-path flag (float == 0). Pure compute — no HTTP/storage
// concerns, matching tool-construction-core's own compute/render separation discipline.
// Units are caller-supplied day-offsets, never real dates (same posture as
// tool-typeset's TimeAxis) — the caller maps offsets back to real dates if it wants them.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Task {
    pub task_id: String,
    pub cost_code: String,
    pub description: String,
    pub duration_days: f64,
    pub depends_on: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize))]
pub struct ComputedTask {
    pub task_id: String,
    pub early_start: f64,
    pub early_finish: f64,
    pub late_start: f64,
    pub late_finish: f64,
    pub float: f64,
    pub critical: bool,
}

/// Why a schedule could not be computed. More kinds may be added.
#[derive(Debug, PartialEq)]
#[non_exhaustive]
pub enum CpmError {
    UnknownDependency {
        task_id: String,
        missing: String,
    },
    Cycle,
    /// Two tasks carry the same `task_id`.
    DuplicateTask {
        task_id: String,
    },
    /// A duration that is not a finite number of days, or is below zero.
    BadDuration {
        task_id: String,
    },
    /// The durations add up to more than a finite number can hold.
    Overflow,
}

impl fmt::Display for CpmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CpmError::UnknownDependency { task_id, missing } => {
                write!(f, "task {task_id} depends on unknown task {missing}")
            }
            CpmError::Cycle => write!(f, "dependency graph contains a cycle"),
            CpmError::DuplicateTask { task_id } => {
                write!(f, "task id {task_id} is used by more than one task")
            }
            CpmError::BadDuration { task_id } => write!(
                f,
                "task {task_id} has a duration that is not a finite number of days of at least zero"
            ),
            CpmError::Overflow => write!(f, "the durations add up to more than a number can hold"),
        }
    }
}

/// Check every task and turn each dependency name into the position of that task. Nothing past
/// this point looks a name up, so nothing past it can miss.
fn resolve(tasks: &[Task]) -> Result<Vec<Vec<usize>>, CpmError> {
    let mut pos: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, t) in tasks.iter().enumerate() {
        if !(t.duration_days.is_finite() && t.duration_days >= 0.0) {
            return Err(CpmError::BadDuration {
                task_id: t.task_id.clone(),
            });
        }
        if pos.insert(t.task_id.as_str(), i).is_some() {
            return Err(CpmError::DuplicateTask {
                task_id: t.task_id.clone(),
            });
        }
    }
    tasks
        .iter()
        .map(|t| {
            t.depends_on
                .iter()
                .map(|d| {
                    pos.get(d.as_str())
                        .copied()
                        .ok_or_else(|| CpmError::UnknownDependency {
                            task_id: t.task_id.clone(),
                            missing: d.clone(),
                        })
                })
                .collect()
        })
        .collect()
}

fn put(v: &mut [f64], i: usize, x: f64) {
    if let Some(slot) = v.get_mut(i) {
        *slot = x;
    }
}

fn duration(tasks: &[Task], i: usize) -> f64 {
    tasks.get(i).map_or(0.0, |t| t.duration_days)
}

/// Forward pass: `early_start` = max(`early_finish` of all dependencies), 0 if none.
fn forward(tasks: &[Task], deps: &[Vec<usize>], order: &[usize]) -> (Vec<f64>, Vec<f64>) {
    let n = tasks.len();
    let (mut early_start, mut early_finish) = (vec![0.0_f64; n], vec![0.0_f64; n]);
    for &i in order {
        let es = deps
            .get(i)
            .into_iter()
            .flatten()
            .filter_map(|&d| early_finish.get(d).copied())
            .fold(0.0_f64, f64::max);
        put(&mut early_start, i, es);
        put(&mut early_finish, i, es + duration(tasks, i));
    }
    (early_start, early_finish)
}

/// Backward pass, in reverse topological order: `late_finish` = min(`late_start` of
/// successors), or `project_finish` for a sink task with no successors.
fn backward(
    tasks: &[Task],
    deps: &[Vec<usize>],
    order: &[usize],
    project_finish: f64,
) -> (Vec<f64>, Vec<f64>) {
    let n = tasks.len();
    let mut successors: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, ds) in deps.iter().enumerate() {
        for &d in ds {
            if let Some(s) = successors.get_mut(d) {
                s.push(i);
            }
        }
    }
    let (mut late_start, mut late_finish) = (vec![0.0_f64; n], vec![0.0_f64; n]);
    for &i in order.iter().rev() {
        let succ = successors.get(i).map(Vec::as_slice).unwrap_or_default();
        let lf = if succ.is_empty() {
            project_finish
        } else {
            succ.iter()
                .filter_map(|&s| late_start.get(s).copied())
                .fold(f64::MAX, f64::min)
        };
        put(&mut late_finish, i, lf);
        put(&mut late_start, i, lf - duration(tasks, i));
    }
    (late_start, late_finish)
}

/// Topologically sorts tasks by dependency (Kahn's algorithm), then runs the
/// forward and backward passes. Errors on a duplicate id, a bad duration, an unknown
/// dependency, a cycle or an overflow rather than silently producing a wrong schedule.
///
/// # Errors
/// See [`CpmError`].
pub fn compute(tasks: &[Task]) -> Result<Vec<ComputedTask>, CpmError> {
    let deps = resolve(tasks)?;
    let order = topo_order(tasks, &deps)?;
    let (early_start, early_finish) = forward(tasks, &deps, &order);
    let project_finish = early_finish.iter().copied().fold(0.0_f64, f64::max);
    if !project_finish.is_finite() {
        return Err(CpmError::Overflow);
    }
    let (late_start, late_finish) = backward(tasks, &deps, &order, project_finish);
    Ok(order
        .iter()
        .filter_map(|&i| {
            let t = tasks.get(i)?;
            let (es, ef) = (*early_start.get(i)?, *early_finish.get(i)?);
            let (ls, lf) = (*late_start.get(i)?, *late_finish.get(i)?);
            let float = ls - es;
            Some(ComputedTask {
                task_id: t.task_id.clone(),
                early_start: es,
                early_finish: ef,
                late_start: ls,
                late_finish: lf,
                float,
                critical: float.abs() < 1e-9,
            })
        })
        .collect())
}

fn topo_order(tasks: &[Task], deps: &[Vec<usize>]) -> Result<Vec<usize>, CpmError> {
    let n = deps.len();
    let id = |i: usize| tasks.get(i).map_or("", |t| t.task_id.as_str());
    let by_id = |a: &usize, b: &usize| id(*a).cmp(id(*b));
    let mut in_degree: Vec<usize> = deps.iter().map(Vec::len).collect();
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, ds) in deps.iter().enumerate() {
        for &d in ds {
            if let Some(v) = dependents.get_mut(d) {
                v.push(i);
            }
        }
    }
    let mut queue: Vec<usize> = (0..n).filter(|&i| in_degree.get(i) == Some(&0)).collect();
    queue.sort_by(by_id); // deterministic order for equal-priority ready tasks
    let mut next = 0;
    while let Some(&i) = queue.get(next) {
        next += 1;
        let mut ready = Vec::new();
        for &d in dependents.get(i).into_iter().flatten() {
            if let Some(e) = in_degree.get_mut(d) {
                *e = e.saturating_sub(1);
                if *e == 0 {
                    ready.push(d);
                }
            }
        }
        ready.sort_by(by_id);
        queue.extend(ready);
    }
    if queue.len() == n {
        Ok(queue)
    } else {
        Err(CpmError::Cycle)
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)] // known answers are whole numbers of days, compared exactly on purpose
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn task(id: &str, duration: f64, deps: &[&str]) -> Task {
        Task {
            task_id: id.into(),
            cost_code: "TEST".into(),
            description: id.into(),
            duration_days: duration,
            depends_on: deps.iter().map(ToString::to_string).collect(),
        }
    }

    #[test]
    fn single_task_has_zero_float_and_is_critical() {
        let tasks = vec![task("A", 5.0, &[])];
        let result = compute(&tasks).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].early_start, 0.0);
        assert_eq!(result[0].early_finish, 5.0);
        assert!(result[0].critical);
    }

    /// Classic 3-task diamond: A -> B, A -> C, B+C -> D. B (3d) and C (7d) run in
    /// parallel off A; D can't start until both finish. C is on the critical path;
    /// B has 4 days of float. Known-answer fixture per the approved plan.
    #[test]
    fn diamond_dependency_known_critical_path() {
        let tasks = vec![
            task("A", 2.0, &[]),
            task("B", 3.0, &["A"]),
            task("C", 7.0, &["A"]),
            task("D", 1.0, &["B", "C"]),
        ];
        let result = compute(&tasks).unwrap();
        let by_id: BTreeMap<_, _> = result.iter().map(|t| (t.task_id.as_str(), t)).collect();

        assert_eq!(by_id["A"].early_start, 0.0);
        assert_eq!(by_id["A"].early_finish, 2.0);
        assert!(by_id["A"].critical);

        assert_eq!(by_id["B"].early_start, 2.0);
        assert_eq!(by_id["B"].early_finish, 5.0);
        assert_eq!(by_id["B"].float, 4.0);
        assert!(!by_id["B"].critical);

        assert_eq!(by_id["C"].early_start, 2.0);
        assert_eq!(by_id["C"].early_finish, 9.0);
        assert_eq!(by_id["C"].float, 0.0);
        assert!(by_id["C"].critical);

        assert_eq!(by_id["D"].early_start, 9.0);
        assert_eq!(by_id["D"].early_finish, 10.0);
        assert!(by_id["D"].critical);

        // Project finish is 10 days — the longest path (A->C->D), not the A->B->D
        // path, confirming the forward pass takes the max, not the first-seen dep.
        let project_finish = result
            .iter()
            .map(|t| t.early_finish)
            .fold(0.0_f64, f64::max);
        assert_eq!(project_finish, 10.0);
    }

    #[test]
    fn unknown_dependency_is_an_error_not_a_silent_zero() {
        let tasks = vec![task("A", 1.0, &["ghost"])];
        assert_eq!(
            compute(&tasks),
            Err(CpmError::UnknownDependency {
                task_id: "A".into(),
                missing: "ghost".into()
            })
        );
    }

    #[test]
    fn cycle_is_detected_not_infinite_looped() {
        let tasks = vec![task("A", 1.0, &["B"]), task("B", 1.0, &["A"])];
        assert_eq!(compute(&tasks), Err(CpmError::Cycle));
    }

    #[test]
    fn a_task_id_used_twice_is_refused() {
        let tasks = vec![task("A", 1.0, &[]), task("A", 2.0, &[])];
        assert_eq!(
            compute(&tasks),
            Err(CpmError::DuplicateTask {
                task_id: "A".into()
            })
        );
    }

    #[test]
    fn a_duration_that_is_not_a_finite_number_of_days_at_least_zero_is_refused() {
        for d in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            let tasks = vec![task("A", d, &[])];
            assert_eq!(
                compute(&tasks),
                Err(CpmError::BadDuration {
                    task_id: "A".into()
                }),
                "{d}"
            );
        }
        assert!(compute(&[task("A", 0.0, &[])]).is_ok());
    }

    #[test]
    fn durations_that_add_past_the_largest_number_are_an_overflow_not_a_schedule() {
        let tasks = vec![task("A", 1e308, &[]), task("B", 1e308, &["A"])];
        assert_eq!(compute(&tasks), Err(CpmError::Overflow));
    }

    #[test]
    fn a_task_that_depends_on_itself_is_a_cycle() {
        assert_eq!(compute(&[task("A", 1.0, &["A"])]), Err(CpmError::Cycle));
    }

    #[test]
    fn no_tasks_is_an_empty_schedule() {
        assert_eq!(compute(&[]), Ok(vec![]));
    }

    #[test]
    fn a_dependency_listed_twice_counts_once_for_the_dates() {
        let tasks = vec![task("A", 2.0, &[]), task("B", 3.0, &["A", "A"])];
        let r = compute(&tasks).unwrap();
        assert_eq!((r[1].early_start, r[1].early_finish), (2.0, 5.0));
    }

    #[test]
    fn tasks_that_are_ready_together_come_out_in_id_order_whatever_the_input_order() {
        let a = vec![
            task("C", 1.0, &[]),
            task("A", 1.0, &[]),
            task("B", 1.0, &[]),
        ];
        let b = vec![
            task("B", 1.0, &[]),
            task("C", 1.0, &[]),
            task("A", 1.0, &[]),
        ];
        let ids = |v: Vec<ComputedTask>| v.into_iter().map(|t| t.task_id).collect::<Vec<_>>();
        assert_eq!(ids(compute(&a).unwrap()), ["A", "B", "C"]);
        assert_eq!(ids(compute(&b).unwrap()), ["A", "B", "C"]);
    }
}
