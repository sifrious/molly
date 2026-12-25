//! The finished example run, and ways to change it before it is replayed.
#![allow(dead_code)]

use molly_loop::facilitator::{Action, Reason, Texts, next};
use molly_loop::gaps::Missing;
use molly_loop::run::Run;
use molly_loop::step::Step;
use serde_json::{Value, json};

/// The run document and the texts of `fixtures/queue-reply.json`.
pub struct Example {
    pub run: Value,
    pub texts: Texts,
}

pub fn example() -> Example {
    let text = include_str!("../fixtures/queue-reply.json");
    let mut value: Value = serde_json::from_str(text).unwrap();
    Example {
        texts: serde_json::from_value(value["texts"].take()).unwrap(),
        run: value["run"].take(),
    }
}

impl Example {
    /// Keeps the journal up to and including this step.
    pub fn until(mut self, step: Step) -> Self {
        let entries = self.run["entries"].as_array_mut().unwrap();
        entries.truncate(step as usize + 1);
        self
    }

    pub fn record(&mut self, step: Step) -> &mut Value {
        &mut self.run["entries"][step as usize]["record"]
    }

    /// Sets one value of a step's record, by JSON pointer.
    pub fn set(mut self, step: Step, pointer: &str, value: Value) -> Self {
        *self.record(step).pointer_mut(pointer).expect(pointer) = value;
        self
    }

    /// Takes one field out of an object of a step's record.
    pub fn without(mut self, step: Step, object: &str, field: &str) -> Self {
        let object = self.record(step).pointer_mut(object).unwrap();
        object.as_object_mut().unwrap().remove(field).unwrap();
        self
    }

    pub fn entry(mut self, entry: Value) -> Self {
        self.run["entries"].as_array_mut().unwrap().push(entry);
        self
    }

    pub fn load(&self) -> Result<Run, String> {
        serde_json::from_value(self.run.clone()).map_err(|error| error.to_string())
    }

    pub fn next(&self) -> Action {
        next(&self.load().unwrap(), &self.texts)
    }

    /// The step that is refused, and the names of the missing fields.
    pub fn refused(&self) -> (Step, Vec<String>) {
        match self.next() {
            Action::Run {
                step,
                reason: Reason::Refused { missing, .. },
            }
            | Action::AskPerson { step, missing, .. } => (step, fields(&missing)),
            other => panic!("nothing was refused: {other:?}"),
        }
    }

    pub fn sha256(&self, step: Step) -> String {
        self.load().unwrap().record(step).unwrap().sha256()
    }
}

pub fn fields(missing: &[Missing]) -> Vec<String> {
    missing.iter().map(|m| m.field.clone()).collect()
}

pub fn person() -> Value {
    json!({"kind": "person", "name": "Sample Reviewer"})
}
