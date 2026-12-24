//! Port of `LifecycleEvent`, `LifecycleLog` and the history `RecordLifecycleEvent::load` builds:
//! the events of `.molly/lifecycle.jsonl` merged with the rows of `molly_lifecycle_events`.

use std::collections::HashSet;

use molly_bloom::display_status::DisplayStatus;
use molly_phpjson::{Array, Value as Php, decode, key_from_str};
use molly_seams::value::from_php;
use molly_settings::CodedError;
use rusqlite::Connection;
use serde_json::Value;

use super::time::is_contract_time;

const SCHEMA: &str = "molly.lifecycle_event.v1";

/// `LifecycleEventType`, by value.
const TYPES: [&str; 29] = [
    "created",
    "workspace_prepared",
    "dispatch_requested",
    "agent_started",
    "proposal_received",
    "edits_accepted",
    "edits_rejected",
    "verification_started",
    "verification_finished",
    "retry_scheduled",
    "approval_requested",
    "test_locked",
    "approval_resolved",
    "pull_request_opened",
    "merged",
    "stopped",
    "failed",
    "recovered",
    "handed_off",
    "start_refused",
    "command.requested",
    "command.started",
    "command.completed",
    "command.failed",
    "check.recorded",
    "artifact.recorded",
    "recommendation.recorded",
    "handoff.requested",
    "handoff.acknowledged",
];

/// One lifecycle event, with the fields the journal reads.
#[derive(Debug, Clone)]
pub struct Event {
    pub event_id: String,
    pub kind: String,
    pub known: bool,
    pub task_id: String,
    pub payload: Value,
}

impl Event {
    /// `type()`: the type, or `None` for an event of another schema or an unknown type.
    pub fn known_type(&self) -> Option<&str> {
        self.known.then_some(self.kind.as_str())
    }
}

fn field_invalid(message: String) -> CodedError {
    CodedError::new(format!("CONTRACT_FIELD_INVALID: {message}"))
}

/// `JsonDocument::string`.
fn string<'a>(data: &'a Array, key: &str) -> Result<&'a str, CodedError> {
    match data.get(&key_from_str(key)) {
        Some(Php::Str(text)) if !text.is_empty() => Ok(text),
        _ => Err(field_invalid(format!("{key} must be a non-empty string."))),
    }
}

/// `JsonDocument::assertUuid`, which also lowercases.
fn assert_uuid(value: &str, key: &str) -> Result<String, CodedError> {
    let groups: Vec<&str> = value.split('-').collect();
    let widths = [8, 4, 4, 4, 12];
    let valid = groups.len() == widths.len()
        && groups.iter().zip(widths).all(|(group, width)| {
            group.len() == width && group.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
    if valid {
        Ok(value.to_ascii_lowercase())
    } else {
        Err(field_invalid(format!("{key} must be a UUID.")))
    }
}

/// `LifecycleEvent::fromArray`.
pub fn event_from_array(data: &Array) -> Result<Event, CodedError> {
    let schema = match data.get(&key_from_str("schema")) {
        Some(Php::Str(schema)) if !schema.is_empty() => schema.clone(),
        _ => {
            return Err(CodedError::new(
                "CONTRACT_SCHEMA_INVALID: A lifecycle event needs a schema.",
            ));
        }
    };
    let kind = string(data, "type")?.to_owned();
    let known = schema == SCHEMA && TYPES.contains(&kind.as_str());

    let event_id = assert_uuid(string(data, "event_id")?, "event_id")?;
    if !is_contract_time(string(data, "occurred_at")?) {
        return Err(field_invalid(
            "occurred_at must be an ISO-8601 timestamp.".to_owned(),
        ));
    }
    let task_id = assert_uuid(string(data, "task_id")?, "task_id")?;
    match data.get(&key_from_str("run_id")) {
        None | Some(Php::Null) => {}
        Some(Php::Str(run)) if !run.is_empty() => {
            assert_uuid(run, "run_id")?;
        }
        Some(_) => {
            return Err(field_invalid(
                "run_id must be a non-empty string or null.".to_owned(),
            ));
        }
    }
    let payload = match data.get(&key_from_str("payload")) {
        Some(Php::Array(payload)) if payload.is_empty() || !payload.is_list() => {
            from_php(&Php::Array(payload.clone()))
        }
        _ => return Err(field_invalid("payload must be an object.".to_owned())),
    };

    Ok(Event {
        event_id,
        kind,
        known,
        task_id,
        payload,
    })
}

/// `LifecycleEvent::fromJson`: a line of the file.
fn event_from_json(line: &str) -> Result<Event, CodedError> {
    match decode(line, 512) {
        Ok(Php::Array(data)) if !data.is_list() => event_from_array(&data),
        _ => Err(CodedError::new(
            "CONTRACT_JSON_INVALID: A contract document must be a JSON object.",
        )),
    }
}

/// `LifecycleLog`: events in the order they were recorded, one per event ID.
#[derive(Debug, Default)]
pub struct Log {
    events: Vec<Event>,
    ids: HashSet<String>,
}

impl Log {
    /// `record($event)`: a second event with the same ID is ignored.
    pub fn record(&mut self, event: Event) -> bool {
        if !self.ids.insert(event.event_id.clone()) {
            return false;
        }
        self.events.push(event);

        true
    }

    /// `contains($eventId)`.
    pub fn contains(&self, event_id: &str) -> bool {
        self.ids.contains(event_id)
    }

    /// `events($taskId)`.
    pub fn events_of<'a>(&'a self, task_id: &'a str) -> impl Iterator<Item = &'a Event> {
        self.events
            .iter()
            .filter(move |event| event.task_id == task_id)
    }

    /// `fromText($text)`: lines that are not valid events are skipped.
    pub fn from_text(text: &str) -> Self {
        let mut log = Self::default();
        for line in text.split('\n') {
            let blank = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\u{0B}');
            if line.trim_matches(blank).is_empty() {
                continue;
            }
            if let Ok(event) = event_from_json(line) {
                log.record(event);
            }
        }

        log
    }

    /// `history($text, $recorded)`: first the events only the file holds, then every recorded one.
    pub fn history(text: &str, recorded: Vec<Event>) -> Self {
        let file = Self::from_text(text);
        let mut recorded_log = Self::default();
        for event in recorded {
            recorded_log.record(event);
        }
        let mut log = Self::default();
        for event in file.events {
            if !recorded_log.contains(&event.event_id) {
                log.record(event);
            }
        }
        for event in recorded_log.events {
            log.record(event);
        }

        log
    }

    /// `latestOf($taskId, ApprovalResolved)` is not null.
    pub fn has_approval_resolved(&self, task_id: &str) -> bool {
        self.events_of(task_id)
            .any(|event| event.known_type() == Some("approval_resolved"))
    }

    /// `displayStatus($taskId, $digest)`: the status the events of the task say, or `None`.
    pub fn display_status(&self, task_id: &str, digest: Option<&str>) -> Option<DisplayStatus> {
        let mut status = None;
        for event in self.events_of(task_id) {
            let Some(kind) = event.known_type() else {
                continue;
            };
            status = match kind {
                "created" | "test_locked" => Some(DisplayStatus::Pending),
                "workspace_prepared" => Some(DisplayStatus::Preparing),
                "dispatch_requested"
                | "agent_started"
                | "proposal_received"
                | "edits_accepted"
                | "edits_rejected"
                | "verification_started"
                | "verification_finished"
                | "retry_scheduled"
                | "recovered" => Some(DisplayStatus::Running),
                "approval_requested" => Some(DisplayStatus::AwaitingApproval),
                "approval_resolved" => {
                    let approved = crate::task_journal::at_text(&event.payload, "approved_digest");
                    if digest.is_some() && approved == digest {
                        Some(DisplayStatus::Approved)
                    } else {
                        Some(DisplayStatus::AwaitingApproval)
                    }
                }
                "pull_request_opened" => Some(DisplayStatus::Approved),
                "handed_off" => Some(DisplayStatus::HandedOff),
                "stopped" => Some(DisplayStatus::Stopped),
                "failed" => Some(DisplayStatus::Failed),
                "merged" => Some(DisplayStatus::Merged),
                _ => status,
            };
        }

        status
    }
}

fn column(row: &rusqlite::Row<'_>, index: usize) -> Php {
    match row.get_ref(index) {
        Ok(rusqlite::types::ValueRef::Text(bytes)) => {
            Php::Str(String::from_utf8_lossy(bytes).into_owned())
        }
        Ok(rusqlite::types::ValueRef::Integer(number)) => Php::Str(number.to_string()),
        _ => Php::Null,
    }
}

/// `LifecycleEventRow::event()` for each row of a query that selects, in order: `event_id`,
/// `type`, `task_id`, `run_id`, `occurred_at`, `payload`.
pub fn read_events(
    connection: &Connection,
    query: &str,
    parameter: &str,
) -> Result<Vec<Event>, CodedError> {
    let database =
        |error: rusqlite::Error| CodedError::new(format!("DATABASE_UNREADABLE: {error}"));
    let mut statement = connection.prepare(query).map_err(database)?;
    let rows = statement
        .query_map([parameter], |row| {
            let mut data = Array::new();
            data.set(key_from_str("schema"), Php::Str(SCHEMA.to_owned()));
            for (index, name) in ["event_id", "type", "task_id", "run_id", "occurred_at"]
                .into_iter()
                .enumerate()
            {
                data.set(key_from_str(name), column(row, index));
            }
            let payload = match column(row, 5) {
                Php::Str(text) => decode(&text, 512).unwrap_or(Php::Null),
                _ => Php::Null,
            };
            data.set(key_from_str("payload"), payload);

            Ok(data)
        })
        .map_err(database)?;

    let mut events = Vec::new();
    for data in rows {
        events.push(event_from_array(&data.map_err(database)?)?);
    }

    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASK: &str = "11111111-1111-4111-8111-111111111111";

    fn line(event_id: &str, kind: &str, payload: &str) -> String {
        format!(
            "{{\"schema\":\"{SCHEMA}\",\"event_id\":\"{event_id}\",\"type\":\"{kind}\",\"occurred_at\":\"2026-12-24T07:17:49Z\",\"task_id\":\"{TASK}\",\"run_id\":null,\"payload\":{payload}}}"
        )
    }

    #[test]
    fn the_file_skips_lines_that_are_not_events() {
        let text = format!(
            "{}\nnot json\n\n{{}}\n{}\n",
            line("22222222-2222-4222-8222-222222222222", "created", "{}"),
            line("33333333-3333-4333-8333-333333333333", "failed", "{}"),
        );
        let log = Log::from_text(&text);
        assert_eq!(log.events_of(TASK).count(), 2);
        assert_eq!(log.display_status(TASK, None), Some(DisplayStatus::Failed));
    }

    #[test]
    fn a_recorded_event_replaces_the_file_line_with_its_id() {
        let id = "22222222-2222-4222-8222-222222222222";
        let text = format!("{}\n", line(id, "created", "{}"));
        let recorded = Log::from_text(&line(id, "merged", "{}"));
        let history = Log::history(&text, recorded.events);
        let kinds: Vec<&str> = history
            .events_of(TASK)
            .map(|event| event.kind.as_str())
            .collect();
        assert_eq!(kinds, ["merged"]);
    }

    #[test]
    fn an_approval_counts_only_for_the_digest_it_names() {
        let text = [
            line(
                "22222222-2222-4222-8222-222222222222",
                "approval_requested",
                "{}",
            ),
            line(
                "33333333-3333-4333-8333-333333333333",
                "approval_resolved",
                "{\"approved_digest\":\"abc\"}",
            ),
        ]
        .join("\n");
        let log = Log::from_text(&text);
        assert!(log.has_approval_resolved(TASK));
        assert_eq!(
            log.display_status(TASK, Some("abc")),
            Some(DisplayStatus::Approved)
        );
        assert_eq!(
            log.display_status(TASK, Some("other")),
            Some(DisplayStatus::AwaitingApproval)
        );
        assert_eq!(
            log.display_status(TASK, None),
            Some(DisplayStatus::AwaitingApproval)
        );
    }

    #[test]
    fn unknown_types_and_schemas_do_not_change_the_status() {
        let text = [
            line("22222222-2222-4222-8222-222222222222", "running_late", "{}"),
            line(
                "33333333-3333-4333-8333-333333333333",
                "start_refused",
                "{}",
            ),
        ]
        .join("\n");
        assert_eq!(Log::from_text(&text).display_status(TASK, None), None);
    }

    #[test]
    fn a_payload_that_is_a_list_is_refused() {
        let text = line("22222222-2222-4222-8222-222222222222", "created", "[1]");
        assert_eq!(Log::from_text(&text).events_of(TASK).count(), 0);
    }
}
