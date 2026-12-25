//! Keyboard navigation, operator pause and cancel, and frame backpressure.
//!
//! Navigation is view state. Pausing freezes the visual clock; it does not stop events from
//! being applied. Cancel records that the operator asked to cancel; the workspace shows a task
//! as cancelled only after a `state_changed` event says so.
//!
//! [`FrameScheduler`] applies every event to the snapshot before it decides anything, then
//! drops the frame for that event when the frame budget of its interval is spent.

use serde_json::{Value, json};

use super::events::{SessionView, TaskView, WorkerView, WorkspaceEvent, WorkspaceSnapshot};
use super::scene::RenderClock;

/// Log lines one PageUp or PageDown scrolls.
pub const LOG_PAGE: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEvent {
    Up,
    Down,
    Left,
    Right,
    Tab,
    Enter,
    PageUp,
    PageDown,
    Pause,
    Cancel,
    Quit,
}

impl KeyEvent {
    pub fn parse(name: &str) -> Option<KeyEvent> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "up" => KeyEvent::Up,
            "down" => KeyEvent::Down,
            "left" => KeyEvent::Left,
            "right" => KeyEvent::Right,
            "tab" => KeyEvent::Tab,
            "enter" => KeyEvent::Enter,
            "pageup" | "pgup" => KeyEvent::PageUp,
            "pagedown" | "pgdn" => KeyEvent::PageDown,
            "p" | "pause" => KeyEvent::Pause,
            "c" | "cancel" => KeyEvent::Cancel,
            "q" | "quit" => KeyEvent::Quit,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            KeyEvent::Up => "up",
            KeyEvent::Down => "down",
            KeyEvent::Left => "left",
            KeyEvent::Right => "right",
            KeyEvent::Tab => "tab",
            KeyEvent::Enter => "enter",
            KeyEvent::PageUp => "pageup",
            KeyEvent::PageDown => "pagedown",
            KeyEvent::Pause => "pause",
            KeyEvent::Cancel => "cancel",
            KeyEvent::Quit => "quit",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    Sessions,
    Workers,
    Nodes,
    Log,
}

impl Pane {
    const ORDER: [Pane; 4] = [Pane::Sessions, Pane::Workers, Pane::Nodes, Pane::Log];

    pub fn name(self) -> &'static str {
        match self {
            Pane::Sessions => "sessions",
            Pane::Workers => "workers",
            Pane::Nodes => "nodes",
            Pane::Log => "log",
        }
    }

    fn position(self) -> usize {
        Pane::ORDER.iter().position(|p| *p == self).unwrap_or(0)
    }

    fn next(self) -> Pane {
        Pane::ORDER[(self.position() + 1) % Pane::ORDER.len()]
    }

    fn previous(self) -> Pane {
        Pane::ORDER[(self.position() + Pane::ORDER.len() - 1) % Pane::ORDER.len()]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NavigationState {
    pub pane: Pane,
    pub session: usize,
    pub worker: usize,
    /// Position in [`WorkspaceSnapshot::dag_order`].
    pub node: usize,
    /// The task whose details are shown, once Enter picked one.
    pub selected: Option<String>,
    /// Log lines back from the newest.
    pub log_scroll: usize,
    pub paused_at_ms: Option<u64>,
    pub cancel_requested_at_ms: Option<u64>,
    pub quit: bool,
    pub keys: Vec<KeyEvent>,
}

fn clamp_step(index: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    index.min(len - 1).saturating_add_signed(delta).min(len - 1)
}

impl NavigationState {
    /// Apply one key at visual time `now_ms`. Keys after Quit are ignored and return false.
    pub fn apply(&mut self, key: KeyEvent, snapshot: &WorkspaceSnapshot, now_ms: u64) -> bool {
        if self.quit {
            return false;
        }
        self.keys.push(key);
        let order = snapshot.dag_order();
        let max_scroll = snapshot.logs.len().saturating_sub(1);

        match key {
            KeyEvent::Tab => self.pane = self.pane.next(),
            KeyEvent::Up | KeyEvent::Down => {
                let delta: isize = if key == KeyEvent::Up { -1 } else { 1 };
                match self.pane {
                    Pane::Sessions => {
                        self.session = clamp_step(self.session, delta, snapshot.sessions.len());
                    }
                    Pane::Workers => {
                        self.worker = clamp_step(self.worker, delta, snapshot.workers.len());
                    }
                    Pane::Nodes => self.node = clamp_step(self.node, delta, order.len()),
                    Pane::Log => {
                        self.log_scroll = if key == KeyEvent::Up {
                            (self.log_scroll + 1).min(max_scroll)
                        } else {
                            self.log_scroll.saturating_sub(1)
                        };
                    }
                }
            }
            KeyEvent::Left | KeyEvent::Right if self.pane == Pane::Nodes => {
                if let Some(next) = self.follow_edge(snapshot, &order, key == KeyEvent::Left) {
                    self.node = next;
                }
            }
            KeyEvent::Left => self.pane = self.pane.previous(),
            KeyEvent::Right => self.pane = self.pane.next(),
            KeyEvent::Enter => self.enter(snapshot, &order),
            KeyEvent::PageUp => self.log_scroll = (self.log_scroll + LOG_PAGE).min(max_scroll),
            KeyEvent::PageDown => self.log_scroll = self.log_scroll.saturating_sub(LOG_PAGE),
            KeyEvent::Pause => {
                self.paused_at_ms = match self.paused_at_ms {
                    Some(_) => None,
                    None => Some(now_ms),
                };
            }
            KeyEvent::Cancel => {
                self.cancel_requested_at_ms.get_or_insert(now_ms);
            }
            KeyEvent::Quit => self.quit = true,
        }

        true
    }

    /// Left goes to the focused node's first dependency, Right to its first dependent.
    fn follow_edge(
        &self,
        snapshot: &WorkspaceSnapshot,
        order: &[(usize, usize)],
        to_dependency: bool,
    ) -> Option<usize> {
        let focused = &snapshot.tasks[self.focused_node(order)?];
        let target = if to_dependency {
            focused
                .depends_on
                .iter()
                .find_map(|id| snapshot.tasks.iter().position(|t| t.id == *id))
        } else {
            order
                .iter()
                .map(|(i, _)| *i)
                .find(|i| snapshot.tasks[*i].depends_on.contains(&focused.id))
        }?;

        order.iter().position(|(i, _)| *i == target)
    }

    fn enter(&mut self, snapshot: &WorkspaceSnapshot, order: &[(usize, usize)]) {
        match self.pane {
            Pane::Sessions => {
                if let Some(session) = self.focused_session(snapshot) {
                    if let Some(first) = snapshot
                        .workers
                        .iter()
                        .position(|w| w.session == session.id)
                    {
                        self.worker = first;
                    }
                    self.pane = Pane::Workers;
                }
            }
            Pane::Workers => {
                let task = self
                    .focused_worker(snapshot)
                    .and_then(|w| snapshot.worker_task(&w.id));
                if let Some(task) = task {
                    if let Some(position) = order
                        .iter()
                        .position(|(i, _)| snapshot.tasks[*i].id == task.id)
                    {
                        self.node = position;
                    }
                    self.selected = Some(task.id.clone());
                    self.pane = Pane::Nodes;
                }
            }
            Pane::Nodes => {
                if let Some(index) = self.focused_node(order) {
                    self.selected = Some(snapshot.tasks[index].id.clone());
                }
            }
            Pane::Log => self.log_scroll = 0,
        }
    }

    pub fn focused_session<'a>(&self, snapshot: &'a WorkspaceSnapshot) -> Option<&'a SessionView> {
        let last = snapshot.sessions.len().checked_sub(1)?;
        snapshot.sessions.get(self.session.min(last))
    }

    pub fn focused_worker<'a>(&self, snapshot: &'a WorkspaceSnapshot) -> Option<&'a WorkerView> {
        let last = snapshot.workers.len().checked_sub(1)?;
        snapshot.workers.get(self.worker.min(last))
    }

    /// The task index of the focused node, clamped to the current order.
    pub fn focused_node(&self, order: &[(usize, usize)]) -> Option<usize> {
        let last = order.len().checked_sub(1)?;
        order.get(self.node.min(last)).map(|(index, _)| *index)
    }

    /// The task whose details are shown: the selected one, else the focused node.
    pub fn detail_task<'a>(
        &self,
        snapshot: &'a WorkspaceSnapshot,
        order: &[(usize, usize)],
    ) -> Option<&'a TaskView> {
        self.selected
            .as_deref()
            .and_then(|id| snapshot.task(id))
            .or_else(|| self.focused_node(order).map(|i| &snapshot.tasks[i]))
    }

    /// While paused, every frame is drawn at the tick of the pause.
    pub fn visual_clock(&self, clock: RenderClock) -> RenderClock {
        match self.paused_at_ms {
            Some(tick_ms) => RenderClock { tick_ms, ..clock },
            None => clock,
        }
    }

    pub fn control(&self) -> &'static str {
        if self.quit {
            "quit"
        } else if self.cancel_requested_at_ms.is_some() {
            "cancel-requested"
        } else if self.paused_at_ms.is_some() {
            "paused"
        } else {
            "live"
        }
    }

    pub fn to_json(&self, snapshot: &WorkspaceSnapshot) -> Value {
        let order = snapshot.dag_order();
        json!({
            "focus": self.pane.name(),
            "session": self.focused_session(snapshot).map(|s| s.id.clone()),
            "worker": self.focused_worker(snapshot).map(|w| w.id.clone()),
            "node": self.focused_node(&order).map(|i| snapshot.tasks[i].id.clone()),
            "selected": self.selected,
            "log_scroll": self.log_scroll,
            "control": self.control(),
            "paused_at_ms": self.paused_at_ms,
            "cancel_requested_at_ms": self.cancel_requested_at_ms,
            "keys": self.keys.iter().map(|k| k.name()).collect::<Vec<_>>(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackpressurePolicy {
    /// Length of one frame window on the event clock.
    pub frame_interval_ms: u64,
    /// Frames that may render in one window. Later frames in the window are dropped.
    pub burst_budget: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Telemetry {
    pub events_processed: u64,
    pub frames_rendered: u64,
    pub frames_dropped: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameDecision {
    Render,
    Drop,
}

#[derive(Clone, Debug)]
pub struct FrameScheduler {
    policy: BackpressurePolicy,
    window: Option<u64>,
    in_window: u32,
    telemetry: Telemetry,
}

impl FrameScheduler {
    pub fn new(policy: BackpressurePolicy) -> FrameScheduler {
        FrameScheduler {
            policy,
            window: None,
            in_window: 0,
            telemetry: Telemetry::default(),
        }
    }

    /// Apply `event` to `snapshot`, always, then decide whether a frame renders for it.
    pub fn offer(
        &mut self,
        snapshot: &mut WorkspaceSnapshot,
        event: &WorkspaceEvent,
    ) -> FrameDecision {
        snapshot.apply(event);
        self.telemetry.events_processed += 1;

        let window = event
            .at_ms
            .checked_div(self.policy.frame_interval_ms)
            .unwrap_or(event.at_ms);
        if self.window != Some(window) {
            self.window = Some(window);
            self.in_window = 0;
        }
        if self.in_window < self.policy.burst_budget {
            self.in_window += 1;
            self.telemetry.frames_rendered += 1;
            FrameDecision::Render
        } else {
            self.telemetry.frames_dropped += 1;
            FrameDecision::Drop
        }
    }

    /// Count the frame shown after the stream ends, which always renders. Returns its index.
    pub fn present(&mut self) -> u64 {
        self.telemetry.frames_rendered += 1;
        self.telemetry.frames_rendered - 1
    }

    pub fn telemetry(&self) -> Telemetry {
        self.telemetry
    }

    pub fn policy(&self) -> BackpressurePolicy {
        self.policy
    }
}

#[cfg(test)]
mod tests {
    use super::super::events::{EventKind, SAMPLE_EVENTS, parse_events};
    use super::*;

    fn sample() -> WorkspaceSnapshot {
        WorkspaceSnapshot::from_events(&parse_events(SAMPLE_EVENTS).expect("sample"))
    }

    fn log(at_ms: u64, line: &str) -> WorkspaceEvent {
        WorkspaceEvent {
            at_ms,
            kind: EventKind::Log {
                session: "s".into(),
                worker: None,
                task: None,
                line: line.into(),
            },
        }
    }

    #[test]
    fn term_render_keys_parse_by_name_and_letter() {
        assert_eq!(KeyEvent::parse("p"), Some(KeyEvent::Pause));
        assert_eq!(KeyEvent::parse("PageUp"), Some(KeyEvent::PageUp));
        assert_eq!(KeyEvent::parse(" q "), Some(KeyEvent::Quit));
        assert_eq!(KeyEvent::parse("escape"), None);
    }

    #[test]
    fn term_render_tab_cycles_panes_and_arrows_clamp() {
        let snapshot = sample();
        let mut nav = NavigationState::default();
        assert_eq!(nav.pane, Pane::Sessions);
        nav.apply(KeyEvent::Up, &snapshot, 0);
        assert_eq!(nav.session, 0, "clamped at the top");
        for _ in 0..10 {
            nav.apply(KeyEvent::Down, &snapshot, 0);
        }
        assert_eq!(
            nav.session,
            snapshot.sessions.len() - 1,
            "clamped at the bottom"
        );
        for expected in [Pane::Workers, Pane::Nodes, Pane::Log, Pane::Sessions] {
            nav.apply(KeyEvent::Tab, &snapshot, 0);
            assert_eq!(nav.pane, expected);
        }
    }

    #[test]
    fn term_render_enter_on_a_worker_selects_its_task() {
        let snapshot = sample();
        let mut nav = NavigationState::default();
        nav.apply(KeyEvent::Tab, &snapshot, 0);
        nav.apply(KeyEvent::Down, &snapshot, 0);
        nav.apply(KeyEvent::Enter, &snapshot, 0);
        assert_eq!(nav.pane, Pane::Nodes);
        let order = snapshot.dag_order();
        let expected = snapshot.worker_task("w2").map(|t| t.id.clone());
        assert_eq!(nav.selected, expected);
        assert_eq!(
            nav.detail_task(&snapshot, &order).map(|t| t.id.clone()),
            expected
        );
    }

    #[test]
    fn term_render_left_and_right_follow_dag_edges() {
        let snapshot = sample();
        let order = snapshot.dag_order();
        let mut nav = NavigationState {
            pane: Pane::Nodes,
            ..NavigationState::default()
        };
        nav.node = order
            .iter()
            .position(|(i, _)| snapshot.tasks[*i].id == "t2")
            .expect("t2");
        nav.apply(KeyEvent::Right, &snapshot, 0);
        assert_eq!(
            nav.focused_node(&order)
                .map(|i| snapshot.tasks[i].id.as_str()),
            Some("t3")
        );
        nav.apply(KeyEvent::Left, &snapshot, 0);
        nav.apply(KeyEvent::Left, &snapshot, 0);
        assert_eq!(
            nav.focused_node(&order)
                .map(|i| snapshot.tasks[i].id.as_str()),
            Some("t1")
        );
    }

    #[test]
    fn term_render_log_scroll_pages_and_clamps() {
        let snapshot = sample();
        let mut nav = NavigationState::default();
        nav.apply(KeyEvent::PageUp, &snapshot, 0);
        assert_eq!(nav.log_scroll, LOG_PAGE.min(snapshot.logs.len() - 1));
        for _ in 0..5 {
            nav.apply(KeyEvent::PageUp, &snapshot, 0);
        }
        assert_eq!(nav.log_scroll, snapshot.logs.len() - 1);
        nav.apply(KeyEvent::PageDown, &snapshot, 0);
        nav.apply(KeyEvent::PageDown, &snapshot, 0);
        assert_eq!(nav.log_scroll, 0);
    }

    #[test]
    fn term_render_pause_freezes_the_visual_clock_and_toggles() {
        let snapshot = sample();
        let mut nav = NavigationState::default();
        nav.apply(KeyEvent::Pause, &snapshot, 700);
        let frozen = nav.visual_clock(RenderClock {
            tick_ms: 9_000,
            frame_index: 4,
        });
        assert_eq!(frozen.tick_ms, 700);
        assert_eq!(frozen.frame_index, 4);
        assert_eq!(nav.control(), "paused");
        nav.apply(KeyEvent::Pause, &snapshot, 800);
        assert_eq!(
            nav.visual_clock(RenderClock {
                tick_ms: 9_000,
                frame_index: 4
            })
            .tick_ms,
            9_000
        );
    }

    #[test]
    fn term_render_cancel_is_operator_state_and_quit_stops_keys() {
        let snapshot = sample();
        let before = snapshot.clone();
        let mut nav = NavigationState::default();
        nav.apply(KeyEvent::Cancel, &snapshot, 50);
        nav.apply(KeyEvent::Cancel, &snapshot, 90);
        assert_eq!(
            nav.cancel_requested_at_ms,
            Some(50),
            "the first request is kept"
        );
        assert_eq!(nav.control(), "cancel-requested");
        assert_eq!(snapshot, before, "keys never change the workspace");
        assert!(nav.apply(KeyEvent::Quit, &snapshot, 0));
        assert!(!nav.apply(KeyEvent::Tab, &snapshot, 0));
        assert_eq!(nav.control(), "quit");
        assert_eq!(nav.pane, Pane::Sessions);
    }

    #[test]
    fn term_render_bursts_drop_frames_but_never_events() {
        let mut snapshot = WorkspaceSnapshot::default();
        let mut scheduler = FrameScheduler::new(BackpressurePolicy {
            frame_interval_ms: 100,
            burst_budget: 2,
        });
        let mut decisions = Vec::new();
        for i in 0..50 {
            decisions.push(scheduler.offer(&mut snapshot, &log(1_000, &format!("line {i}"))));
        }
        decisions.push(scheduler.offer(&mut snapshot, &log(1_150, "after")));
        let telemetry = scheduler.telemetry();
        assert_eq!(telemetry.events_processed, 51);
        assert_eq!(snapshot.events_applied, 51);
        assert_eq!(snapshot.logs.len(), 51, "every event is in the snapshot");
        assert_eq!(telemetry.frames_rendered, 3);
        assert_eq!(telemetry.frames_dropped, 48);
        assert_eq!(
            decisions[..2],
            [FrameDecision::Render, FrameDecision::Render]
        );
        assert_eq!(decisions[2], FrameDecision::Drop);
        assert_eq!(
            decisions[50],
            FrameDecision::Render,
            "a new window renders again"
        );
        assert_eq!(scheduler.present(), 3);
    }

    #[test]
    fn term_render_a_zero_budget_drops_every_intermediate_frame() {
        let mut snapshot = WorkspaceSnapshot::default();
        let mut scheduler = FrameScheduler::new(BackpressurePolicy {
            frame_interval_ms: 0,
            burst_budget: 0,
        });
        for at in 0..5 {
            assert_eq!(
                scheduler.offer(&mut snapshot, &log(at, "x")),
                FrameDecision::Drop
            );
        }
        assert_eq!(scheduler.telemetry().frames_dropped, 5);
        assert_eq!(snapshot.logs.len(), 5);
    }
}
