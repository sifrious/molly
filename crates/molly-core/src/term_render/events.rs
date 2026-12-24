//! The authoritative workspace events and the snapshot folded from them.
//!
//! Every state, count and progress figure in a [`WorkspaceSnapshot`] comes from an event. A task
//! that no `task_queued` or `state_changed` event names has no state: it is unreported, not
//! queued. Progress is the last `progress` event a task reported, or nothing; the renderer never
//! derives a percentage from time, frame counts or other tasks.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The built-in multi-session stream `molly-core render` uses when `--events` is not given.
pub const SAMPLE_EVENTS: &str = include_str!("sample_events.jsonl");

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunState {
    Queued,
    Running,
    Blocked,
    Recovering,
    Passed,
    Failed,
    Paused,
    Cancelled,
}

impl RunState {
    pub const ALL: [RunState; 8] = [
        RunState::Queued,
        RunState::Running,
        RunState::Blocked,
        RunState::Recovering,
        RunState::Passed,
        RunState::Failed,
        RunState::Paused,
        RunState::Cancelled,
    ];

    pub fn name(self) -> &'static str {
        match self {
            RunState::Queued => "queued",
            RunState::Running => "running",
            RunState::Blocked => "blocked",
            RunState::Recovering => "recovering",
            RunState::Passed => "passed",
            RunState::Failed => "failed",
            RunState::Paused => "paused",
            RunState::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckOutcome {
    Pending,
    Passed,
    Failed,
    Skipped,
}

impl CheckOutcome {
    pub fn name(self) -> &'static str {
        match self {
            CheckOutcome::Pending => "pending",
            CheckOutcome::Passed => "passed",
            CheckOutcome::Failed => "failed",
            CheckOutcome::Skipped => "skipped",
        }
    }
}

/// One line of the event log. `at_ms` is the source's own timestamp, not the renderer's clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceEvent {
    pub at_ms: u64,
    #[serde(flatten)]
    pub kind: EventKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventKind {
    SessionStarted {
        session: String,
        title: String,
    },
    SessionEnded {
        session: String,
    },
    WorkerStarted {
        session: String,
        worker: String,
        #[serde(default)]
        label: String,
    },
    TaskQueued {
        session: String,
        task: String,
        title: String,
        #[serde(default)]
        worker: Option<String>,
        #[serde(default)]
        depends_on: Vec<String>,
    },
    StateChanged {
        task: String,
        state: RunState,
        #[serde(default)]
        reason: Option<String>,
    },
    DependencyBlocked {
        task: String,
        blocker: String,
        reason: String,
    },
    DependencyCleared {
        task: String,
        blocker: String,
    },
    Progress {
        task: String,
        done: u64,
        total: u64,
        #[serde(default)]
        unit: Option<String>,
    },
    ProcessStarted {
        task: String,
        command: String,
    },
    ProcessExited {
        task: String,
        #[serde(default)]
        exit_code: Option<i32>,
    },
    Verification {
        task: String,
        check: String,
        outcome: CheckOutcome,
        #[serde(default)]
        detail: Option<String>,
    },
    Recovery {
        task: String,
        action: String,
        attempt: u32,
    },
    Log {
        session: String,
        #[serde(default)]
        worker: Option<String>,
        #[serde(default)]
        task: Option<String>,
        line: String,
    },
}

/// Read a JSON array of events, or one JSON object per line. Blank lines are skipped.
pub fn parse_events(text: &str) -> Result<Vec<WorkspaceEvent>, String> {
    if text.trim_start().starts_with('[') {
        return serde_json::from_str(text).map_err(|error| format!("events: {error}"));
    }
    text.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(number, line)| {
            serde_json::from_str(line)
                .map_err(|error| format!("events line {}: {error}", number + 1))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionView {
    pub id: String,
    pub title: String,
    pub ended: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerView {
    pub id: String,
    pub session: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    pub at_ms: u64,
    pub from: Option<RunState>,
    pub to: RunState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocker {
    pub id: String,
    pub reason: String,
    pub since_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub outcome: CheckOutcome,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryAction {
    pub at_ms: u64,
    pub action: String,
    pub attempt: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessView {
    pub command: String,
    pub exit_code: Option<i32>,
    pub exited: bool,
}

/// Progress as the task reported it. There is no other kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportedProgress {
    pub done: u64,
    pub total: u64,
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskView {
    pub id: String,
    pub session: Option<String>,
    pub title: Option<String>,
    pub worker: Option<String>,
    pub depends_on: Vec<String>,
    /// `None` until an event reports a state.
    pub state: Option<RunState>,
    pub state_reason: Option<String>,
    pub transitions: Vec<Transition>,
    pub progress: Option<ReportedProgress>,
    /// Events that named this task.
    pub events: u64,
    pub blockers: Vec<Blocker>,
    pub checks: Vec<Check>,
    pub recoveries: Vec<RecoveryAction>,
    pub process: Option<ProcessView>,
}

impl TaskView {
    fn new(id: &str) -> TaskView {
        TaskView {
            id: id.to_owned(),
            session: None,
            title: None,
            worker: None,
            depends_on: Vec::new(),
            state: None,
            state_reason: None,
            transitions: Vec::new(),
            progress: None,
            events: 0,
            blockers: Vec::new(),
            checks: Vec::new(),
            recoveries: Vec::new(),
            process: None,
        }
    }

    pub fn state_since_ms(&self) -> Option<u64> {
        self.transitions.last().map(|t| t.at_ms)
    }

    pub fn progress_json(&self) -> Value {
        match &self.progress {
            Some(p) => json!({
                "reported": true,
                "done": p.done,
                "total": p.total,
                "unit": p.unit,
            }),
            None => json!({"reported": false, "events": self.events}),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    pub at_ms: u64,
    pub session: String,
    pub worker: Option<String>,
    pub task: Option<String>,
    pub line: String,
}

/// The workspace as the events so far describe it. Lists keep first-appearance order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    pub sessions: Vec<SessionView>,
    pub workers: Vec<WorkerView>,
    pub tasks: Vec<TaskView>,
    pub logs: Vec<LogLine>,
    pub events_applied: u64,
    pub last_event_ms: Option<u64>,
}

impl WorkspaceSnapshot {
    #[cfg(test)]
    pub fn from_events(events: &[WorkspaceEvent]) -> WorkspaceSnapshot {
        let mut snapshot = WorkspaceSnapshot::default();
        for event in events {
            snapshot.apply(event);
        }

        snapshot
    }

    pub fn task(&self, id: &str) -> Option<&TaskView> {
        self.tasks.iter().find(|task| task.id == id)
    }

    fn task_mut(&mut self, id: &str) -> &mut TaskView {
        let index = match self.tasks.iter().position(|task| task.id == id) {
            Some(index) => index,
            None => {
                self.tasks.push(TaskView::new(id));
                self.tasks.len() - 1
            }
        };

        &mut self.tasks[index]
    }

    /// A task referenced by another event, such as a dependency, without counting an event for it.
    fn mention(&mut self, id: &str) {
        self.task_mut(id);
    }

    fn touch(&mut self, id: &str) -> &mut TaskView {
        let task = self.task_mut(id);
        task.events += 1;
        task
    }

    fn session_mut(&mut self, id: &str) -> &mut SessionView {
        let index = match self.sessions.iter().position(|s| s.id == id) {
            Some(index) => index,
            None => {
                self.sessions.push(SessionView {
                    id: id.to_owned(),
                    title: String::new(),
                    ended: false,
                });
                self.sessions.len() - 1
            }
        };

        &mut self.sessions[index]
    }

    pub fn apply(&mut self, event: &WorkspaceEvent) {
        self.events_applied += 1;
        self.last_event_ms = Some(event.at_ms);
        let at_ms = event.at_ms;

        match &event.kind {
            EventKind::SessionStarted { session, title } => {
                self.session_mut(session).title.clone_from(title);
            }
            EventKind::SessionEnded { session } => self.session_mut(session).ended = true,
            EventKind::WorkerStarted {
                session,
                worker,
                label,
            } => {
                self.session_mut(session);
                match self.workers.iter_mut().find(|w| w.id == *worker) {
                    Some(existing) => {
                        existing.session.clone_from(session);
                        existing.label.clone_from(label);
                    }
                    None => self.workers.push(WorkerView {
                        id: worker.clone(),
                        session: session.clone(),
                        label: label.clone(),
                    }),
                }
            }
            EventKind::TaskQueued {
                session,
                task,
                title,
                worker,
                depends_on,
            } => {
                self.session_mut(session);
                for dependency in depends_on {
                    self.mention(dependency);
                }
                let view = self.touch(task);
                view.session = Some(session.clone());
                view.title = Some(title.clone());
                view.worker.clone_from(worker);
                view.depends_on.clone_from(depends_on);
                if view.state.is_none() {
                    view.state = Some(RunState::Queued);
                    view.transitions.push(Transition {
                        at_ms,
                        from: None,
                        to: RunState::Queued,
                    });
                }
            }
            EventKind::StateChanged {
                task,
                state,
                reason,
            } => {
                let view = self.touch(task);
                view.transitions.push(Transition {
                    at_ms,
                    from: view.state,
                    to: *state,
                });
                view.state = Some(*state);
                view.state_reason.clone_from(reason);
            }
            EventKind::DependencyBlocked {
                task,
                blocker,
                reason,
            } => {
                let view = self.touch(task);
                match view.blockers.iter_mut().find(|b| b.id == *blocker) {
                    Some(existing) => existing.reason.clone_from(reason),
                    None => view.blockers.push(Blocker {
                        id: blocker.clone(),
                        reason: reason.clone(),
                        since_ms: at_ms,
                    }),
                }
            }
            EventKind::DependencyCleared { task, blocker } => {
                self.touch(task).blockers.retain(|b| b.id != *blocker);
            }
            EventKind::Progress {
                task,
                done,
                total,
                unit,
            } => {
                self.touch(task).progress = Some(ReportedProgress {
                    done: *done,
                    total: *total,
                    unit: unit.clone(),
                });
            }
            EventKind::ProcessStarted { task, command } => {
                self.touch(task).process = Some(ProcessView {
                    command: command.clone(),
                    exit_code: None,
                    exited: false,
                });
            }
            EventKind::ProcessExited { task, exit_code } => {
                let view = self.touch(task);
                let process = view.process.get_or_insert_with(|| ProcessView {
                    command: String::new(),
                    exit_code: None,
                    exited: false,
                });
                process.exit_code = *exit_code;
                process.exited = true;
            }
            EventKind::Verification {
                task,
                check,
                outcome,
                detail,
            } => {
                let view = self.touch(task);
                match view.checks.iter_mut().find(|c| c.name == *check) {
                    Some(existing) => {
                        existing.outcome = *outcome;
                        existing.detail.clone_from(detail);
                    }
                    None => view.checks.push(Check {
                        name: check.clone(),
                        outcome: *outcome,
                        detail: detail.clone(),
                    }),
                }
            }
            EventKind::Recovery {
                task,
                action,
                attempt,
            } => {
                self.touch(task).recoveries.push(RecoveryAction {
                    at_ms,
                    action: action.clone(),
                    attempt: *attempt,
                });
            }
            EventKind::Log {
                session,
                worker,
                task,
                line,
            } => {
                self.session_mut(session);
                if let Some(task) = task {
                    self.touch(task);
                }
                self.logs.push(LogLine {
                    at_ms,
                    session: session.clone(),
                    worker: worker.clone(),
                    task: task.clone(),
                    line: line.clone(),
                });
            }
        }
    }

    /// How many tasks are in each state, in [`RunState::ALL`] order, then the unreported count.
    pub fn counts(&self) -> (Vec<(RunState, usize)>, usize) {
        let counts = RunState::ALL
            .into_iter()
            .map(|state| {
                let n = self.tasks.iter().filter(|t| t.state == Some(state)).count();
                (state, n)
            })
            .collect();
        let unreported = self.tasks.iter().filter(|t| t.state.is_none()).count();

        (counts, unreported)
    }

    /// The task a worker's row shows: a running or recovering one if there is one, else the
    /// one whose state changed last. Ties go to the task queued later.
    pub fn worker_task(&self, worker: &str) -> Option<&TaskView> {
        self.tasks
            .iter()
            .filter(|task| task.worker.as_deref() == Some(worker))
            .max_by_key(|task| {
                let active = matches!(task.state, Some(RunState::Running | RunState::Recovering));
                (active, task.state_since_ms())
            })
    }

    /// Task indices in dependency order with the layer of each: the longest dependency chain
    /// below it. Ties keep first-appearance order. A cycle stops at the number of tasks.
    pub fn dag_order(&self) -> Vec<(usize, usize)> {
        let count = self.tasks.len();
        let index: BTreeMap<&str, usize> = self
            .tasks
            .iter()
            .enumerate()
            .map(|(i, task)| (task.id.as_str(), i))
            .collect();
        let edges: Vec<(usize, usize)> = self
            .tasks
            .iter()
            .enumerate()
            .flat_map(|(i, task)| {
                task.depends_on
                    .iter()
                    .filter_map(|id| index.get(id.as_str()).map(|d| (*d, i)))
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut layer = vec![0usize; count];
        for _ in 0..count {
            let mut changed = false;
            for &(dependency, dependent) in &edges {
                let wanted = (layer[dependency] + 1).min(count);
                if wanted > layer[dependent] {
                    layer[dependent] = wanted;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut order: Vec<(usize, usize)> = layer.into_iter().enumerate().collect();
        order.sort_by_key(|&(index, layer)| (layer, index));

        order
    }

    /// The summary `--mode json` prints: every task with its reported state and progress.
    pub fn summary_json(&self) -> Value {
        let (counts, unreported) = self.counts();
        let mut count_map = serde_json::Map::new();
        for (state, n) in counts {
            count_map.insert(state.name().to_owned(), json!(n));
        }
        count_map.insert("unreported".to_owned(), json!(unreported));

        json!({
            "events_applied": self.events_applied,
            "last_event_ms": self.last_event_ms,
            "counts": count_map,
            "sessions": self.sessions.iter().map(|s| json!({
                "id": s.id,
                "title": s.title,
                "ended": s.ended,
            })).collect::<Vec<_>>(),
            "workers": self.workers.iter().map(|w| json!({
                "id": w.id,
                "session": w.session,
                "task": self.worker_task(&w.id).map(|t| t.id.clone()),
            })).collect::<Vec<_>>(),
            "tasks": self.tasks.iter().map(|t| json!({
                "id": t.id,
                "session": t.session,
                "title": t.title,
                "state": t.state.map(RunState::name),
                "since_ms": t.state_since_ms(),
                "progress": t.progress_json(),
                "depends_on": t.depends_on,
                "blockers": t.blockers.iter().map(|b| json!({"id": b.id, "reason": b.reason})).collect::<Vec<_>>(),
                "checks": t.checks.iter().map(|c| json!({"name": c.name, "outcome": c.outcome.name()})).collect::<Vec<_>>(),
                "recovery": t.recoveries.iter().map(|r| json!({"action": r.action, "attempt": r.attempt, "at_ms": r.at_ms})).collect::<Vec<_>>(),
                "transitions": t.transitions.iter().map(|tr| json!({
                    "at_ms": tr.at_ms,
                    "from": tr.from.map(RunState::name),
                    "to": tr.to.name(),
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "log_lines": self.logs.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(at_ms: u64, kind: EventKind) -> WorkspaceEvent {
        WorkspaceEvent { at_ms, kind }
    }

    fn state(task: &str, state: RunState) -> EventKind {
        EventKind::StateChanged {
            task: task.to_owned(),
            state,
            reason: None,
        }
    }

    #[test]
    fn term_render_sample_events_parse() {
        let events = parse_events(SAMPLE_EVENTS).expect("the sample parses");
        assert!(events.len() > 30);
        let snapshot = WorkspaceSnapshot::from_events(&events);
        assert_eq!(snapshot.sessions.len(), 2);
        assert!(snapshot.workers.len() >= 4);
        assert!(snapshot.tasks.iter().any(|t| !t.blockers.is_empty()));
        assert!(snapshot.tasks.iter().any(|t| !t.recoveries.is_empty()));
    }

    #[test]
    fn term_render_a_referenced_task_has_no_state_until_an_event_reports_one() {
        let snapshot = WorkspaceSnapshot::from_events(&[event(
            0,
            EventKind::TaskQueued {
                session: "s".into(),
                task: "b".into(),
                title: "B".into(),
                worker: None,
                depends_on: vec!["a".into()],
            },
        )]);
        assert_eq!(snapshot.task("a").and_then(|t| t.state), None);
        assert_eq!(snapshot.task("a").map(|t| t.events), Some(0));
        assert_eq!(
            snapshot.task("b").and_then(|t| t.state),
            Some(RunState::Queued)
        );
        assert_eq!(snapshot.counts().1, 1);
    }

    #[test]
    fn term_render_state_follows_events_and_progress_is_never_invented() {
        let mut events = vec![event(
            0,
            EventKind::TaskQueued {
                session: "s".into(),
                task: "t".into(),
                title: "T".into(),
                worker: None,
                depends_on: vec![],
            },
        )];
        let mut snapshot = WorkspaceSnapshot::from_events(&events);
        for (at, next) in [
            (10, RunState::Running),
            (20, RunState::Blocked),
            (30, RunState::Recovering),
            (40, RunState::Passed),
        ] {
            events.push(event(at, state("t", next)));
            snapshot = WorkspaceSnapshot::from_events(&events);
            let task = snapshot.task("t").cloned().expect("task");
            assert_eq!(task.state, Some(next));
            assert_eq!(task.state_since_ms(), Some(at));
            assert_eq!(task.progress, None, "no progress event, no progress");
        }
        let task = snapshot.task("t").expect("task");
        assert_eq!(task.transitions.len(), 5);
        assert_eq!(task.progress_json()["reported"], json!(false));
        assert_eq!(task.progress_json()["events"], json!(5));
    }

    #[test]
    fn term_render_dag_order_puts_dependencies_first_and_survives_cycles() {
        let queued = |task: &str, deps: &[&str]| {
            event(
                0,
                EventKind::TaskQueued {
                    session: "s".into(),
                    task: task.into(),
                    title: task.into(),
                    worker: None,
                    depends_on: deps.iter().map(|d| (*d).to_owned()).collect(),
                },
            )
        };
        let snapshot = WorkspaceSnapshot::from_events(&[
            queued("c", &["b"]),
            queued("b", &["a"]),
            queued("a", &[]),
        ]);
        let order: Vec<&str> = snapshot
            .dag_order()
            .iter()
            .map(|(i, _)| snapshot.tasks[*i].id.as_str())
            .collect();
        assert_eq!(order, vec!["a", "b", "c"]);

        let cycle = WorkspaceSnapshot::from_events(&[queued("x", &["y"]), queued("y", &["x"])]);
        assert_eq!(cycle.dag_order().len(), 2);
    }

    #[test]
    fn term_render_bad_event_lines_name_the_line() {
        let error = parse_events("{\"at_ms\":0,\"type\":\"session_started\",\"session\":\"s\",\"title\":\"S\"}\n\nnot json")
            .expect_err("line 3 is not JSON");
        assert!(error.starts_with("events line 3:"), "{error}");
        assert!(parse_events("[]").expect("empty array").is_empty());
    }
}
