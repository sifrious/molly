//! The three scenes: `evidence-dag`, `code-trace` and `molly-status`.
//!
//! Each scene draws row 0 as a header, the last row as the operator footer when there are at
//! least three rows, and its body between them. Every state, count and progress figure comes
//! from the snapshot. Motion glyphs come from [`SceneContext::motion_frame`], which is constant
//! in every mode but `ansi`.

use super::buffer::{FrameBuffer, Style};
use super::events::{CheckOutcome, RunState, TaskView};
use super::navigator::Pane;
use super::scene::{SceneContext, SceneId};
use super::unicode;

pub fn draw(scene: SceneId, ctx: &SceneContext<'_>, buf: &mut FrameBuffer) {
    if buf.cols() == 0 || buf.rows() == 0 {
        return;
    }
    match scene {
        SceneId::EvidenceDag => evidence_dag(ctx, buf),
        SceneId::CodeTrace => code_trace(ctx, buf),
        SceneId::MollyStatus => molly_status(ctx, buf),
    }
    footer(ctx, buf);
}

pub fn state_style(state: Option<RunState>) -> Style {
    match state {
        None => Style::Unreported,
        Some(RunState::Queued) => Style::Queued,
        Some(RunState::Running) => Style::Running,
        Some(RunState::Blocked) => Style::Blocked,
        Some(RunState::Recovering) => Style::Recovering,
        Some(RunState::Passed) => Style::Passed,
        Some(RunState::Failed) => Style::Failed,
        Some(RunState::Paused) => Style::Paused,
        Some(RunState::Cancelled) => Style::Cancelled,
    }
}

fn state_label(state: Option<RunState>) -> &'static str {
    state.map_or("unreported", RunState::name)
}

fn check_style(outcome: CheckOutcome) -> Style {
    match outcome {
        CheckOutcome::Pending => Style::Queued,
        CheckOutcome::Passed => Style::Passed,
        CheckOutcome::Failed => Style::Failed,
        CheckOutcome::Skipped => Style::Skipped,
    }
}

/// Text parts drawn left to right.
#[derive(Default)]
struct Row {
    parts: Vec<(String, Style)>,
}

impl Row {
    fn add(mut self, text: impl Into<String>, style: Style) -> Row {
        self.push(text, style);
        self
    }

    fn push(&mut self, text: impl Into<String>, style: Style) {
        self.parts.push((text.into(), style));
    }

    fn extend(&mut self, other: Row) {
        self.parts.extend(other.parts);
    }
}

/// Draw a row between `x` and `limit`. A row that does not fit ends with the ellipsis glyph.
fn draw_row(buf: &mut FrameBuffer, ellipsis: &str, x: u16, y: u16, limit: u16, row: &Row) {
    let limit = limit.min(buf.cols());
    let room = usize::from(limit.saturating_sub(x));
    let total: usize = row
        .parts
        .iter()
        .map(|(text, _)| unicode::display_width(text))
        .sum();
    let mut x = x;
    if total <= room {
        for (text, style) in &row.parts {
            x = buf.put_clipped(x, y, limit, text, *style);
        }
        return;
    }
    let mut left = room;
    for (text, style) in &row.parts {
        let width = unicode::display_width(text);
        if width < left {
            x = buf.put_clipped(x, y, limit, text, *style);
            left -= width;
            continue;
        }
        let cut = if width > left {
            unicode::ellipsize(text, left, ellipsis)
        } else {
            // This part fits exactly and the parts after it do not: it ends with the marker.
            let marker = unicode::display_width(ellipsis);
            format!(
                "{}{ellipsis}",
                unicode::take_columns(text, left.saturating_sub(marker))
            )
        };
        buf.put_clipped(x, y, limit, &cut, *style);
        return;
    }
}

/// A rectangle of the frame, filled one row at a time from the top.
struct Region {
    x: u16,
    y: u16,
    limit: u16,
    bottom: u16,
}

impl Region {
    fn rows_left(&self) -> u16 {
        self.bottom.saturating_sub(self.y)
    }

    fn line(&mut self, ctx: &SceneContext<'_>, buf: &mut FrameBuffer, row: &Row) {
        if self.y < self.bottom {
            draw_row(buf, &ctx.glyphs.ellipsis, self.x, self.y, self.limit, row);
            self.y += 1;
        }
    }

    fn heading(
        &mut self,
        ctx: &SceneContext<'_>,
        buf: &mut FrameBuffer,
        title: &str,
        focused: bool,
    ) {
        let row = if focused {
            Row::default()
                .add(format!("{} ", ctx.glyphs.focus), Style::Focus)
                .add(title, Style::Focus)
        } else {
            Row::default().add(title, Style::Heading)
        };
        self.line(ctx, buf, &row);
    }
}

/// Rows between the header and the footer: `(top, bottom)`, bottom exclusive.
fn body(buf: &FrameBuffer) -> (u16, u16) {
    let rows = buf.rows();
    if rows >= 3 {
        (1, rows - 1)
    } else {
        (1.min(rows), rows)
    }
}

/// The left column width when the frame is wide enough for two columns.
fn split(cols: u16, min_cols: u16) -> Option<u16> {
    (cols >= min_cols && cols >= 4)
        .then(|| u16::try_from(u32::from(cols) * 11 / 20).unwrap_or(cols))
}

fn separator(ctx: &SceneContext<'_>, buf: &mut FrameBuffer, x: u16, top: u16, bottom: u16) {
    for y in top..bottom {
        buf.put(x, y, &ctx.glyphs.vbar, Style::Muted);
    }
}

fn pad(text: &str, width: usize) -> String {
    let used = unicode::display_width(text);
    format!("{text}{}", " ".repeat(width.saturating_sub(used)))
}

/// A motion glyph in `ansi`, the `fallback` glyph in every other mode.
fn motion_glyph(
    ctx: &SceneContext<'_>,
    frames: &[String],
    period_ms: u64,
    lane: u64,
    fallback: &str,
) -> String {
    if !ctx.mode.animates() {
        return fallback.to_owned();
    }
    frames
        .get(ctx.motion_frame(period_ms, frames.len(), lane))
        .map_or_else(|| fallback.to_owned(), Clone::clone)
}

fn header(ctx: &SceneContext<'_>, buf: &mut FrameBuffer, title: &str, active: bool, summary: Row) {
    let motion = ctx.assets.scenes.motion;
    let indicator = if active {
        (
            motion_glyph(
                ctx,
                &ctx.glyphs.spinner,
                motion.spinner_ms,
                0,
                ctx.glyphs.state(Some(RunState::Running)),
            ),
            Style::Running,
        )
    } else {
        (ctx.glyphs.idle.clone(), Style::Muted)
    };
    let mut row = Row::default()
        .add(indicator.0, indicator.1)
        .add(" ", Style::Plain)
        .add(title, Style::Title);
    if !summary.parts.is_empty() {
        row.push("  ", Style::Plain);
        row.extend(summary);
    }
    draw_row(buf, &ctx.glyphs.ellipsis, 0, 0, buf.cols(), &row);
}

fn workspace_active(ctx: &SceneContext<'_>) -> bool {
    ctx.snapshot
        .tasks
        .iter()
        .any(|t| matches!(t.state, Some(RunState::Running | RunState::Recovering)))
}

/// Task counts by reported state, and the tasks no event gave a state. States that need
/// attention come first, so a narrow header cuts the settled ones.
fn workspace_summary(ctx: &SceneContext<'_>) -> Row {
    let (counts, unreported) = ctx.snapshot.counts();
    let count = |state: RunState| {
        counts
            .iter()
            .find(|(s, _)| *s == state)
            .map_or(0, |(_, n)| *n)
    };
    let urgent = [
        RunState::Failed,
        RunState::Blocked,
        RunState::Recovering,
        RunState::Running,
    ];
    let settled = [
        RunState::Paused,
        RunState::Queued,
        RunState::Cancelled,
        RunState::Passed,
    ];
    let mut parts: Vec<(String, Style)> = urgent
        .into_iter()
        .map(|s| (count(s), Some(s)))
        .chain(std::iter::once((unreported, None)))
        .chain(settled.into_iter().map(|s| (count(s), Some(s))))
        .filter(|(n, _)| *n > 0)
        .map(|(n, state)| (format!("{n} {}", state_label(state)), state_style(state)))
        .collect();
    if parts.is_empty() {
        parts.push(("no tasks reported".to_owned(), Style::Muted));
    }
    let mut row = Row::default();
    for (index, (text, style)) in parts.into_iter().enumerate() {
        if index > 0 {
            row.push("  ", Style::Plain);
        }
        row.push(text, style);
    }

    row
}

fn footer(ctx: &SceneContext<'_>, buf: &mut FrameBuffer) {
    if buf.rows() < 3 {
        return;
    }
    let nav = ctx.nav;
    let mut row = Row::default();
    if nav.quit {
        row.push("quit", Style::Warning);
    } else if let Some(at) = nav.cancel_requested_at_ms {
        row.push(
            format!("cancel requested at {at}ms, no cancelled event yet"),
            Style::Warning,
        );
    } else if let Some(at) = nav.paused_at_ms {
        row.push(format!("paused at {at}ms"), Style::Paused);
    } else {
        row.push("live", Style::Muted);
    }
    row.push(
        format!(
            "  focus {}  {} events  {}",
            nav.pane.name(),
            ctx.snapshot.events_applied,
            ctx.assets.scenes.keys
        ),
        Style::Muted,
    );
    draw_row(
        buf,
        &ctx.glyphs.ellipsis,
        0,
        buf.rows() - 1,
        buf.cols(),
        &row,
    );
}

fn progress_bar(ctx: &SceneContext<'_>, done: u64, total: u64, width: u64) -> String {
    if total == 0 {
        return String::new();
    }
    let filled = u128::from(done.min(total)) * u128::from(width) / u128::from(total);
    let filled = usize::try_from(filled).unwrap_or(0);
    let width = usize::try_from(width).unwrap_or(0);
    format!(
        "{}{} ",
        ctx.glyphs.bar_full.repeat(filled),
        ctx.glyphs.bar_empty.repeat(width.saturating_sub(filled))
    )
}

/// Reported progress with a bar, or the plain statement that none was reported.
fn progress(ctx: &SceneContext<'_>, task: &TaskView) -> Row {
    match &task.progress {
        Some(p) => {
            let unit = p
                .unit
                .as_deref()
                .map(|u| format!(" {u}"))
                .unwrap_or_default();
            Row::default()
                .add(
                    progress_bar(ctx, p.done, p.total, 8),
                    state_style(task.state),
                )
                .add(format!("{}/{}{unit}", p.done, p.total), Style::Plain)
        }
        None => Row::default().add(
            format!("no progress reported, {} events", task.events),
            Style::Muted,
        ),
    }
}

fn blocked_rows(ctx: &SceneContext<'_>) -> Vec<Row> {
    let g = ctx.glyphs;
    ctx.snapshot
        .tasks
        .iter()
        .flat_map(|task| {
            task.blockers.iter().map(move |b| {
                Row::default()
                    .add(format!("{} ", g.blocker), Style::Blocked)
                    .add(task.id.clone(), Style::Heading)
                    .add(format!(" {} ", g.edge), Style::Edge)
                    .add(b.id.clone(), Style::Blocked)
                    .add(format!(": {}", b.reason), Style::Plain)
            })
        })
        .collect()
}

// molly-status --------------------------------------------------------------------------------

fn molly_status(ctx: &SceneContext<'_>, buf: &mut FrameBuffer) {
    let template = &ctx.assets.scenes.molly_status;
    header(
        ctx,
        buf,
        &template.title,
        workspace_active(ctx),
        workspace_summary(ctx),
    );
    let (top, bottom) = body(buf);
    if top >= bottom {
        return;
    }
    let cols = buf.cols();
    let compact = bottom - top < 10;
    match split(cols, template.two_column_min_cols) {
        Some(left) => {
            let mut status = Region {
                x: 0,
                y: top,
                limit: left - 1,
                bottom,
            };
            status_sections(ctx, buf, &mut status, compact);
            separator(ctx, buf, left, top, bottom);
            let mut log = Region {
                x: left + 2,
                y: top,
                limit: cols,
                bottom,
            };
            log_section(ctx, buf, &mut log, compact);
        }
        None => {
            let mut region = Region {
                x: 0,
                y: top,
                limit: cols,
                bottom,
            };
            status_sections(ctx, buf, &mut region, compact);
            log_section(ctx, buf, &mut region, compact);
        }
    }
}

fn status_sections(
    ctx: &SceneContext<'_>,
    buf: &mut FrameBuffer,
    region: &mut Region,
    compact: bool,
) {
    let template = &ctx.assets.scenes.molly_status;
    let snapshot = ctx.snapshot;
    let nav = ctx.nav;
    let g = ctx.glyphs;

    if !compact {
        region.heading(ctx, buf, &template.sessions, nav.pane == Pane::Sessions);
        let focused = nav.focused_session(snapshot).map(|s| s.id.as_str());
        for session in &snapshot.sessions {
            let mut row = marker(ctx, focused == Some(session.id.as_str()), Pane::Sessions)
                .add(session.id.clone(), Style::Heading)
                .add(format!(" {}", session.title), Style::Plain);
            for state in RunState::ALL {
                let n = snapshot
                    .tasks
                    .iter()
                    .filter(|t| t.session.as_deref() == Some(&session.id) && t.state == Some(state))
                    .count();
                if n > 0 {
                    row.push(format!("  {n} {}", state.name()), state_style(Some(state)));
                }
            }
            if session.ended {
                row.push("  ended", Style::Muted);
            }
            region.line(ctx, buf, &row);
        }
        region.heading(ctx, buf, &template.workers, nav.pane == Pane::Workers);
    }

    let motion = ctx.assets.scenes.motion;
    let focused = nav.focused_worker(snapshot).map(|w| w.id.as_str());
    let id_width = snapshot
        .workers
        .iter()
        .map(|w| unicode::display_width(&w.id))
        .max()
        .unwrap_or(0);
    let task_width = snapshot
        .workers
        .iter()
        .filter_map(|w| snapshot.worker_task(&w.id))
        .map(|t| unicode::display_width(&t.id))
        .max()
        .unwrap_or(0);
    for (lane, worker) in snapshot.workers.iter().enumerate() {
        let lane = lane as u64 + 1;
        let mut row = marker(ctx, focused == Some(worker.id.as_str()), Pane::Workers);
        let Some(task) = snapshot.worker_task(&worker.id) else {
            row.push(format!("{} ", g.idle), Style::Muted);
            row.push(pad(&worker.id, id_width), Style::Plain);
            row.push(" no task reported", Style::Muted);
            region.line(ctx, buf, &row);
            continue;
        };
        let glyph = match task.state {
            Some(RunState::Running) => motion_glyph(
                ctx,
                &g.spinner,
                motion.spinner_ms,
                lane,
                g.state(task.state),
            ),
            Some(RunState::Recovering) => {
                motion_glyph(ctx, &g.pulse, motion.pulse_ms, lane, g.state(task.state))
            }
            other => g.state(other).to_owned(),
        };
        row.push(format!("{glyph} "), state_style(task.state));
        row.push(pad(&worker.id, id_width), Style::Plain);
        row.push(format!(" {} ", pad(&task.id, task_width)), Style::Heading);
        row.push(pad(state_label(task.state), 11), state_style(task.state));
        row.extend(progress(ctx, task));
        if let Some(title) = &task.title {
            row.push(format!("  {title}"), Style::Muted);
        }
        region.line(ctx, buf, &row);
    }

    let blocked = blocked_rows(ctx);
    if !blocked.is_empty() {
        if !compact {
            region.heading(ctx, buf, &template.blocked, false);
        }
        for row in &blocked {
            region.line(ctx, buf, row);
        }
    }

    let recovering: Vec<&TaskView> = snapshot
        .tasks
        .iter()
        .filter(|t| !t.recoveries.is_empty())
        .collect();
    if !recovering.is_empty() {
        if !compact {
            region.heading(ctx, buf, &template.recovery, false);
        }
        for task in recovering {
            let Some(last) = task.recoveries.last() else {
                continue;
            };
            let row = Row::default()
                .add(format!("{} ", g.recovery), Style::Recovering)
                .add(task.id.clone(), Style::Heading)
                .add(
                    format!(
                        " {} attempt {} at {}ms  now ",
                        last.action, last.attempt, last.at_ms
                    ),
                    Style::Plain,
                )
                .add(state_label(task.state), state_style(task.state));
            region.line(ctx, buf, &row);
        }
    }
}

/// Two columns before a list item: the focus glyph when the item has focus in the focused
/// pane, else spaces. Only one item in the frame has focus.
fn marker(ctx: &SceneContext<'_>, focused: bool, pane: Pane) -> Row {
    if focused && ctx.nav.pane == pane {
        Row::default().add(format!("{} ", ctx.glyphs.focus), Style::Focus)
    } else {
        Row::default().add("  ", Style::Plain)
    }
}

fn log_section(ctx: &SceneContext<'_>, buf: &mut FrameBuffer, region: &mut Region, compact: bool) {
    let template = &ctx.assets.scenes.molly_status;
    let logs = &ctx.snapshot.logs;
    let scroll = ctx.nav.log_scroll.min(logs.len().saturating_sub(1));
    if !compact {
        let title = if scroll > 0 {
            format!("{} ({scroll} back)", template.log)
        } else {
            template.log.clone()
        };
        region.heading(ctx, buf, &title, ctx.nav.pane == Pane::Log);
    }
    if logs.is_empty() {
        region.line(
            ctx,
            buf,
            &Row::default().add("no log lines reported", Style::Muted),
        );
        return;
    }
    let end = logs.len() - scroll;
    let start = end.saturating_sub(usize::from(region.rows_left()));
    for line in &logs[start..end] {
        let who = line.worker.as_deref().unwrap_or(&line.session);
        let row = Row::default()
            .add(format!("{:>5}ms ", line.at_ms), Style::Muted)
            .add(format!("{who} "), Style::Edge)
            .add(line.line.clone(), Style::Log);
        region.line(ctx, buf, &row);
    }
}

// evidence-dag --------------------------------------------------------------------------------

fn evidence_dag(ctx: &SceneContext<'_>, buf: &mut FrameBuffer) {
    let template = &ctx.assets.scenes.evidence_dag;
    header(
        ctx,
        buf,
        &template.title,
        workspace_active(ctx),
        workspace_summary(ctx),
    );
    let (top, bottom) = body(buf);
    if top >= bottom {
        return;
    }
    let order = ctx.snapshot.dag_order();
    let cols = buf.cols();
    let compact = bottom - top < 10;
    match split(cols, template.two_column_min_cols) {
        Some(left) => {
            let mut nodes = Region {
                x: 0,
                y: top,
                limit: left - 1,
                bottom,
            };
            let rows = nodes.rows_left();
            node_list(ctx, buf, &mut nodes, &order, rows, compact);
            separator(ctx, buf, left, top, bottom);
            let mut side = Region {
                x: left + 2,
                y: top,
                limit: cols,
                bottom,
            };
            details(ctx, buf, &mut side, &order, compact);
            blocked_list(ctx, buf, &mut side, compact);
        }
        None => {
            let mut region = Region {
                x: 0,
                y: top,
                limit: cols,
                bottom,
            };
            let rows = region.rows_left();
            let cap = if compact { rows } else { (rows * 3 / 5).max(1) };
            node_list(ctx, buf, &mut region, &order, cap, compact);
            details(ctx, buf, &mut region, &order, compact);
            blocked_list(ctx, buf, &mut region, compact);
        }
    }
}

fn node_list(
    ctx: &SceneContext<'_>,
    buf: &mut FrameBuffer,
    region: &mut Region,
    order: &[(usize, usize)],
    cap: u16,
    compact: bool,
) {
    let snapshot = ctx.snapshot;
    let g = ctx.glyphs;
    let mut cap = usize::from(cap);
    if !compact && cap > 0 {
        region.heading(ctx, buf, "Nodes", ctx.nav.pane == Pane::Nodes);
        cap -= 1;
    }
    if order.is_empty() {
        region.line(
            ctx,
            buf,
            &Row::default().add("no tasks reported", Style::Muted),
        );
        return;
    }
    let focused = ctx.nav.node.min(order.len() - 1);
    let detail = ctx.nav.detail_task(snapshot, order).map(|t| t.id.as_str());
    let start = (focused + 1).saturating_sub(cap);
    for (position, &(index, layer)) in order.iter().enumerate().skip(start).take(cap) {
        let task = &snapshot.tasks[index];
        let mut row = marker(ctx, position == focused, Pane::Nodes);
        row.push("  ".repeat(layer.min(4)), Style::Plain);
        row.push(format!("{} ", g.state(task.state)), state_style(task.state));
        let id_style = if detail == Some(task.id.as_str()) {
            Style::Selected
        } else {
            Style::Heading
        };
        row.push(task.id.clone(), id_style);
        row.push(
            format!(" {}", state_label(task.state)),
            state_style(task.state),
        );
        for outcome in [
            CheckOutcome::Passed,
            CheckOutcome::Failed,
            CheckOutcome::Pending,
            CheckOutcome::Skipped,
        ] {
            let n = task.checks.iter().filter(|c| c.outcome == outcome).count();
            if n > 0 {
                row.push(format!(" {}{n}", g.check(outcome)), check_style(outcome));
            }
        }
        if !task.depends_on.is_empty() {
            row.push(format!(" {}", g.edge), Style::Edge);
            for dependency in &task.depends_on {
                let blocked = task.blockers.iter().any(|b| b.id == *dependency);
                let style = if blocked { Style::Blocked } else { Style::Edge };
                row.push(format!(" {dependency}"), style);
            }
        }
        region.line(ctx, buf, &row);
    }
}

fn details(
    ctx: &SceneContext<'_>,
    buf: &mut FrameBuffer,
    region: &mut Region,
    order: &[(usize, usize)],
    compact: bool,
) {
    let template = &ctx.assets.scenes.evidence_dag;
    let g = ctx.glyphs;
    let Some(task) = ctx.nav.detail_task(ctx.snapshot, order) else {
        return;
    };
    if !compact {
        region.heading(
            ctx,
            buf,
            &format!("{}: {}", template.details, task.id),
            false,
        );
    }
    let title = task.title.clone().map_or_else(
        || {
            (
                "no task_queued event names this id".to_owned(),
                Style::Muted,
            )
        },
        |t| (t, Style::Plain),
    );
    region.line(ctx, buf, &Row::default().add(title.0, title.1));

    let mut state = Row::default().add("state ", Style::Muted).add(
        format!("{} {}", g.state(task.state), state_label(task.state)),
        state_style(task.state),
    );
    match task.state_since_ms() {
        Some(at) => state.push(format!(" since {at}ms"), Style::Muted),
        None => state.push(": no event reported a state", Style::Muted),
    }
    if let Some(reason) = &task.state_reason {
        state.push(format!(" ({reason})"), Style::Muted);
    }
    region.line(ctx, buf, &state);

    if task.session.is_some() || task.worker.is_some() {
        let mut row = Row::default();
        if let Some(session) = &task.session {
            row.push(format!("session {session}"), Style::Muted);
        }
        if let Some(worker) = &task.worker {
            row.push(format!("  worker {worker}"), Style::Muted);
        }
        region.line(ctx, buf, &row);
    }

    let mut row = Row::default().add("progress ", Style::Muted);
    row.extend(progress(ctx, task));
    region.line(ctx, buf, &row);

    for blocker in &task.blockers {
        let row = Row::default()
            .add(format!("{} blocked by ", g.blocker), Style::Blocked)
            .add(blocker.id.clone(), Style::Blocked)
            .add(format!(": {}", blocker.reason), Style::Plain);
        region.line(ctx, buf, &row);
    }

    let mut checks = Row::default().add("checks", Style::Muted);
    if task.checks.is_empty() {
        checks.push(" none reported", Style::Muted);
    }
    for check in &task.checks {
        checks.push(
            format!(" {} {}", g.check(check.outcome), check.name),
            check_style(check.outcome),
        );
    }
    region.line(ctx, buf, &checks);

    if let Some(last) = task.recoveries.last() {
        let row = Row::default().add(
            format!(
                "{} {} attempt {} at {}ms",
                g.recovery, last.action, last.attempt, last.at_ms
            ),
            Style::Recovering,
        );
        region.line(ctx, buf, &row);
    }
    if let Some(process) = &task.process {
        let status = match (process.exited, process.exit_code) {
            (false, _) => "running".to_owned(),
            (true, Some(code)) => format!("exit {code}"),
            (true, None) => "exited, no code reported".to_owned(),
        };
        let row = Row::default()
            .add("process ", Style::Muted)
            .add(format!("{} ({status})", process.command), Style::Plain);
        region.line(ctx, buf, &row);
    }
    if !task.transitions.is_empty() {
        let path: Vec<&str> = task.transitions.iter().map(|t| t.to.name()).collect();
        let row = Row::default()
            .add("history ", Style::Muted)
            .add(path.join(", "), Style::Plain);
        region.line(ctx, buf, &row);
    }
}

fn blocked_list(ctx: &SceneContext<'_>, buf: &mut FrameBuffer, region: &mut Region, compact: bool) {
    let rows = blocked_rows(ctx);
    if rows.is_empty() || region.rows_left() == 0 {
        return;
    }
    if !compact {
        region.heading(ctx, buf, &ctx.assets.scenes.evidence_dag.blocked, false);
    }
    for row in &rows {
        region.line(ctx, buf, row);
    }
}

// code-trace ----------------------------------------------------------------------------------

/// Where the script is at a tick: the step being typed and how many of its characters show.
struct TracePosition {
    step: usize,
    typed: usize,
    done: bool,
}

fn trace_position(ctx: &SceneContext<'_>) -> TracePosition {
    let trace = &ctx.assets.trace;
    let mut budget = ctx.clock.tick_ms / trace.char_ms;
    let last = trace.steps.len().saturating_sub(1);
    for (index, step) in trace.steps.iter().enumerate() {
        let chars = step.text.chars().count();
        // A step costs its characters and the newline after it.
        let cost = chars as u64 + 1;
        if budget < cost || index == last {
            let typed = usize::try_from(budget).unwrap_or(usize::MAX).min(chars);
            let done = index == last && budget >= chars as u64;
            // Only ansi types character by character; other modes show whole lines.
            let typed = if ctx.mode.animates() { typed } else { chars };
            return TracePosition {
                step: index,
                typed,
                done,
            };
        }
        budget -= cost;
    }

    TracePosition {
        step: 0,
        typed: 0,
        done: true,
    }
}

fn code_trace(ctx: &SceneContext<'_>, buf: &mut FrameBuffer) {
    let trace = &ctx.assets.trace;
    let template = &ctx.assets.scenes.code_trace;
    let g = ctx.glyphs;
    let position = trace_position(ctx);
    let total = trace.steps.len();
    let mut summary = Row::default().add(trace.file.clone(), Style::Plain);
    if total > 0 {
        let status = if position.done { "  done" } else { "" };
        summary.push(
            format!("  line {}/{total}{status}", position.step + 1),
            Style::Muted,
        );
    }
    header(ctx, buf, &template.title, !position.done, summary);

    let (top, mut bottom) = body(buf);
    if top >= bottom || total == 0 {
        return;
    }
    if bottom - top >= 6 {
        bottom -= 1;
        draw_row(
            buf,
            &g.ellipsis,
            0,
            bottom,
            buf.cols(),
            &Row::default().add(format!("typing-script.v1  {}", template.note), Style::Muted),
        );
    }

    let gutter = total.to_string().len();
    let visible = usize::from(bottom - top);
    let first = (position.step + 1).saturating_sub(visible);
    let motion = ctx.assets.scenes.motion;
    let blink = (ctx.clock.tick_ms / motion.cursor_ms).wrapping_add(ctx.seed);
    let cursor_on = !ctx.mode.animates() || blink % 2 == 0;
    for (offset, index) in (first..=position.step).enumerate() {
        let y = top.saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
        let step = &trace.steps[index];
        let active = index == position.step;
        let number_style = if active {
            Style::ActiveLine
        } else {
            Style::LineNumber
        };
        let mut x = buf.put(0, y, &format!("{:>gutter$} ", index + 1), number_style);
        x = buf.put(x, y, &format!("{} ", g.vbar), Style::Muted);
        let shown: String = if active {
            step.text.chars().take(position.typed).collect()
        } else {
            step.text.clone()
        };
        let span = if active { step.span } else { None };
        let mut offset_chars = 0;
        for cluster in unicode::clusters(&shown) {
            let highlighted =
                span.is_some_and(|[start, end]| offset_chars >= start && offset_chars < end);
            let style = if highlighted {
                Style::Highlight
            } else {
                Style::Plain
            };
            x = buf.put(x, y, &cluster.text, style);
            offset_chars += cluster.text.chars().count();
        }
        if active && cursor_on {
            buf.put(x, y, &g.cursor, Style::Cursor);
        }
    }
}
