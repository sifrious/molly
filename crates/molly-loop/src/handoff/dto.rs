//! The input and output documents of the twelve steps.
//!
//! An output wraps the step's record from [`crate::steps`]. An input holds the change and the
//! earlier records that the step reads: the record of the step before it, which
//! [`Step::receiver`] hands over, and every other record that its check looks at. A record of
//! `drafts`, `publish`, `monitor` or `compare` is optional, because those steps may answer
//! `not_needed`.

use super::{FieldError, GroupContext, SchemaVersion, read, validate};
use crate::change::ChangeRecord;
use crate::run::{Refused, Run};
use crate::step::Step;
use crate::steps::{
    Compare, Drafts, Earlier, Evidence, Fix, FollowUp, Hypothesis, Inventory, Monitor,
    PlanComparison, Publish, Record, Statement, SystemCheck,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What the hypothesis step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HypothesisOutput {
    pub schema_version: SchemaVersion,
    pub record: Hypothesis,
}

/// What the evidence step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceOutput {
    pub schema_version: SchemaVersion,
    pub record: Evidence,
}

/// What the statement step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatementOutput {
    pub schema_version: SchemaVersion,
    pub record: Statement,
}

/// What the inventory step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InventoryOutput {
    pub schema_version: SchemaVersion,
    pub record: Inventory,
}

/// What the fix step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FixOutput {
    pub schema_version: SchemaVersion,
    pub record: Fix,
}

/// What the system check hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SystemCheckOutput {
    pub schema_version: SchemaVersion,
    pub record: SystemCheck,
}

/// What the plan comparison hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanComparisonOutput {
    pub schema_version: SchemaVersion,
    pub record: PlanComparison,
}

/// What the drafts step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftsOutput {
    pub schema_version: SchemaVersion,
    pub record: Drafts,
}

/// What the publish step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PublishOutput {
    pub schema_version: SchemaVersion,
    pub record: Publish,
}

/// What the monitor step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MonitorOutput {
    pub schema_version: SchemaVersion,
    pub record: Monitor,
}

/// What the compare step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareOutput {
    pub schema_version: SchemaVersion,
    pub record: Compare,
}

/// What the follow-up step hands over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FollowUpOutput {
    pub schema_version: SchemaVersion,
    pub record: FollowUp,
}

/// What the hypothesis step receives: the change, with its signal word for word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HypothesisInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the evidence step receives: the hypothesis to test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub hypothesis: Hypothesis,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the statement step receives: the hypothesis, whose authority can stand behind the
/// expected result, and the evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatementInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub hypothesis: Hypothesis,
    pub evidence: Evidence,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the inventory step receives: the statement, whose stories each need a test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InventoryInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub statement: Statement,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the fix step receives: the plan of the statement, and the tests that the inventory
/// locked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FixInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub statement: Statement,
    pub inventory: Inventory,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the system check receives: the systems that the plan names, and the fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SystemCheckInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub statement: Statement,
    pub fix: Fix,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the plan comparison receives: the plan, the locked tests, the fix, and what the system
/// check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanComparisonInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub statement: Statement,
    pub inventory: Inventory,
    pub fix: Fix,
    pub system_check: SystemCheck,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the drafts step receives: the statement and the fix to write about, and the plan
/// comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftsInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub statement: Statement,
    pub fix: Fix,
    pub plan_comparison: PlanComparison,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the publish step receives: the drafts, or `null` when the drafts step had nothing to
/// do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PublishInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub drafts: Option<Drafts>,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the monitor step receives: the fix to watch, and the receipts, or `null` when nothing
/// was published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MonitorInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub fix: Fix,
    pub publish: Option<Publish>,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the compare step receives: the plan, the fix, and the monitor record when the monitor
/// ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub statement: Statement,
    pub fix: Fix,
    pub monitor: Option<Monitor>,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// What the follow-up step receives: every earlier record. A step that had nothing to do has
/// `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FollowUpInput {
    pub schema_version: SchemaVersion,
    pub change: ChangeRecord,
    pub hypothesis: Hypothesis,
    pub evidence: Evidence,
    pub statement: Statement,
    pub inventory: Inventory,
    pub fix: Fix,
    pub system_check: SystemCheck,
    pub plan_comparison: PlanComparison,
    pub drafts: Option<Drafts>,
    pub publish: Option<Publish>,
    pub monitor: Option<Monitor>,
    pub compare: Option<Compare>,
    /// What the supervisor of the group adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_context: Option<GroupContext>,
}

/// The output of any step, tagged with the step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum StepOutput {
    Hypothesis(Box<HypothesisOutput>),
    Evidence(Box<EvidenceOutput>),
    Statement(Box<StatementOutput>),
    Inventory(Box<InventoryOutput>),
    Fix(Box<FixOutput>),
    SystemCheck(Box<SystemCheckOutput>),
    PlanComparison(Box<PlanComparisonOutput>),
    Drafts(Box<DraftsOutput>),
    Publish(Box<PublishOutput>),
    Monitor(Box<MonitorOutput>),
    Compare(Box<CompareOutput>),
    FollowUp(Box<FollowUpOutput>),
}

/// The input of any step, tagged with the step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum StepInput {
    Hypothesis(Box<HypothesisInput>),
    Evidence(Box<EvidenceInput>),
    Statement(Box<StatementInput>),
    Inventory(Box<InventoryInput>),
    Fix(Box<FixInput>),
    SystemCheck(Box<SystemCheckInput>),
    PlanComparison(Box<PlanComparisonInput>),
    Drafts(Box<DraftsInput>),
    Publish(Box<PublishInput>),
    Monitor(Box<MonitorInput>),
    Compare(Box<CompareInput>),
    FollowUp(Box<FollowUpInput>),
}

/// `Record` boxes some records and not others. `Into` moves a record either way.
macro_rules! outputs {
    ($($step:ident: $output:ident),* $(,)?) => {
        impl StepOutput {
            /// Wraps a step record in the current version.
            #[must_use]
            pub fn new(record: Record) -> Self {
                match record {
                    $(Record::$step(record) => {
                        let record: Box<$step> = record.into();
                        let record = *record;
                        let schema_version = SchemaVersion;
                        Self::$step(Box::new($output { schema_version, record }))
                    })*
                }
            }

            #[must_use]
            pub fn step(&self) -> Step {
                match self {
                    $(Self::$step(_) => Step::$step,)*
                }
            }

            /// The step record, as the journal keeps it.
            #[must_use]
            pub fn into_record(self) -> Record {
                match self {
                    $(Self::$step(output) => Record::$step(output.record.into()),)*
                }
            }
        }
    };
}

outputs!(
    Hypothesis: HypothesisOutput,
    Evidence: EvidenceOutput,
    Statement: StatementOutput,
    Inventory: InventoryOutput,
    Fix: FixOutput,
    SystemCheck: SystemCheckOutput,
    PlanComparison: PlanComparisonOutput,
    Drafts: DraftsOutput,
    Publish: PublishOutput,
    Monitor: MonitorOutput,
    Compare: CompareOutput,
    FollowUp: FollowUpOutput,
);

macro_rules! inputs {
    ($($step:ident: $input:ident),* $(,)?) => {
        impl StepInput {
            /// Reads an input document tagged with its step.
            ///
            /// serde reads a tagged enum from a buffered copy, which loses the path of a value
            /// that the Rust type refuses after the schema took it, such as a change record
            /// whose digest does not match. This reads the step's own input type, so that
            /// refusal keeps its path.
            ///
            /// # Errors
            /// Every field that the schema refuses, or the one value that serde refuses.
            pub fn read(document: &Value) -> Result<Self, Vec<FieldError>> {
                let errors = validate::<Self>(document);
                if !errors.is_empty() {
                    return Err(errors);
                }
                let mut alone = document.clone();
                let step = alone.as_object_mut().and_then(|fields| fields.remove("step"));
                let step: Option<Step> = step.and_then(|step| serde_json::from_value(step).ok());
                match step {
                    $(Some(Step::$step) => Ok(Self::$step(Box::new(read::<$input>(&alone)?))),)*
                    None => read(document),
                }
            }

            #[must_use]
            pub fn step(&self) -> Step {
                match self {
                    $(Self::$step(_) => Step::$step,)*
                }
            }

            #[must_use]
            pub fn change(&self) -> &ChangeRecord {
                match self {
                    $(Self::$step(input) => &input.change,)*
                }
            }

            #[must_use]
            pub fn group_context(&self) -> Option<&GroupContext> {
                match self {
                    $(Self::$step(input) => input.group_context.as_ref(),)*
                }
            }

            /// The same input with what the supervisor of the group adds.
            #[must_use]
            pub fn with_group_context(mut self, context: GroupContext) -> Self {
                match &mut self {
                    $(Self::$step(input) => input.group_context = Some(context),)*
                }
                self
            }
        }
    };
}

inputs!(
    Hypothesis: HypothesisInput,
    Evidence: EvidenceInput,
    Statement: StatementInput,
    Inventory: InventoryInput,
    Fix: FixInput,
    SystemCheck: SystemCheckInput,
    PlanComparison: PlanComparisonInput,
    Drafts: DraftsInput,
    Publish: PublishInput,
    Monitor: MonitorInput,
    Compare: CompareInput,
    FollowUp: FollowUpInput,
);

impl StepInput {
    /// The input of a step, from the current records of a run.
    ///
    /// # Errors
    /// When a record that the step needs is not current. An optional record that is missing
    /// is `None`.
    pub fn from_run(run: &Run, step: Step) -> Result<Self, Refused> {
        let mut earlier = Earlier::default();
        for before in Step::ALL.into_iter().filter(|before| *before < step) {
            if let Some(record) = run.record(before) {
                earlier.insert(record);
            }
        }
        let schema_version = SchemaVersion;
        let change = run.change().clone();
        let need = |from: Step| Refused(format!("the {step} input needs a current {from} record"));
        let hypothesis = || {
            earlier
                .hypothesis()
                .cloned()
                .ok_or_else(|| need(Step::Hypothesis))
        };
        let evidence = || {
            earlier
                .evidence()
                .cloned()
                .ok_or_else(|| need(Step::Evidence))
        };
        let statement = || {
            earlier
                .statement()
                .cloned()
                .ok_or_else(|| need(Step::Statement))
        };
        let inventory = || {
            earlier
                .inventory()
                .cloned()
                .ok_or_else(|| need(Step::Inventory))
        };
        let fix = || earlier.fix().cloned().ok_or_else(|| need(Step::Fix));
        let system_check = || {
            earlier
                .system_check()
                .cloned()
                .ok_or_else(|| need(Step::SystemCheck))
        };
        let plan_comparison = || {
            earlier
                .plan_comparison()
                .cloned()
                .ok_or_else(|| need(Step::PlanComparison))
        };
        Ok(match step {
            Step::Hypothesis => Self::Hypothesis(Box::new(HypothesisInput {
                schema_version,
                change,
                group_context: None,
            })),
            Step::Evidence => Self::Evidence(Box::new(EvidenceInput {
                schema_version,
                change,
                group_context: None,
                hypothesis: hypothesis()?,
            })),
            Step::Statement => Self::Statement(Box::new(StatementInput {
                schema_version,
                change,
                group_context: None,
                hypothesis: hypothesis()?,
                evidence: evidence()?,
            })),
            Step::Inventory => Self::Inventory(Box::new(InventoryInput {
                schema_version,
                change,
                group_context: None,
                statement: statement()?,
            })),
            Step::Fix => Self::Fix(Box::new(FixInput {
                schema_version,
                change,
                group_context: None,
                statement: statement()?,
                inventory: inventory()?,
            })),
            Step::SystemCheck => Self::SystemCheck(Box::new(SystemCheckInput {
                schema_version,
                change,
                group_context: None,
                statement: statement()?,
                fix: fix()?,
            })),
            Step::PlanComparison => Self::PlanComparison(Box::new(PlanComparisonInput {
                schema_version,
                change,
                group_context: None,
                statement: statement()?,
                inventory: inventory()?,
                fix: fix()?,
                system_check: system_check()?,
            })),
            Step::Drafts => Self::Drafts(Box::new(DraftsInput {
                schema_version,
                change,
                group_context: None,
                statement: statement()?,
                fix: fix()?,
                plan_comparison: plan_comparison()?,
            })),
            Step::Publish => Self::Publish(Box::new(PublishInput {
                schema_version,
                change,
                group_context: None,
                drafts: earlier.drafts().cloned(),
            })),
            Step::Monitor => Self::Monitor(Box::new(MonitorInput {
                schema_version,
                change,
                group_context: None,
                fix: fix()?,
                publish: earlier.publish().cloned(),
            })),
            Step::Compare => Self::Compare(Box::new(CompareInput {
                schema_version,
                change,
                group_context: None,
                statement: statement()?,
                fix: fix()?,
                monitor: earlier.monitor().cloned(),
            })),
            Step::FollowUp => Self::FollowUp(Box::new(FollowUpInput {
                schema_version,
                change,
                group_context: None,
                hypothesis: hypothesis()?,
                evidence: evidence()?,
                statement: statement()?,
                inventory: inventory()?,
                fix: fix()?,
                system_check: system_check()?,
                plan_comparison: plan_comparison()?,
                drafts: earlier.drafts().cloned(),
                publish: earlier.publish().cloned(),
                monitor: earlier.monitor().cloned(),
                compare: earlier.compare().cloned(),
            })),
        })
    }

    /// The earlier records that the input carries, in the order of the steps. Insert them
    /// into an [`Earlier`] to check the step's record against them.
    #[must_use]
    pub fn records(&self) -> Vec<Record> {
        let hypothesis = |record: &Hypothesis| Record::Hypothesis(Box::new(record.clone()));
        let statement = |record: &Statement| Record::Statement(Box::new(record.clone()));
        let monitor = |record: &Monitor| Record::Monitor(Box::new(record.clone()));
        match self {
            Self::Hypothesis(_) => Vec::new(),
            Self::Evidence(input) => vec![hypothesis(&input.hypothesis)],
            Self::Statement(input) => vec![
                hypothesis(&input.hypothesis),
                Record::Evidence(Box::new(input.evidence.clone())),
            ],
            Self::Inventory(input) => vec![statement(&input.statement)],
            Self::Fix(input) => vec![
                statement(&input.statement),
                Record::Inventory(input.inventory.clone()),
            ],
            Self::SystemCheck(input) => {
                vec![statement(&input.statement), Record::Fix(input.fix.clone())]
            }
            Self::PlanComparison(input) => vec![
                statement(&input.statement),
                Record::Inventory(input.inventory.clone()),
                Record::Fix(input.fix.clone()),
                Record::SystemCheck(input.system_check.clone()),
            ],
            Self::Drafts(input) => vec![
                statement(&input.statement),
                Record::Fix(input.fix.clone()),
                Record::PlanComparison(input.plan_comparison.clone()),
            ],
            Self::Publish(input) => input.drafts.iter().cloned().map(Record::Drafts).collect(),
            Self::Monitor(input) => {
                let mut records = vec![Record::Fix(input.fix.clone())];
                records.extend(input.publish.iter().cloned().map(Record::Publish));
                records
            }
            Self::Compare(input) => {
                let mut records = vec![statement(&input.statement), Record::Fix(input.fix.clone())];
                records.extend(input.monitor.iter().map(monitor));
                records
            }
            Self::FollowUp(input) => {
                let mut records = vec![
                    hypothesis(&input.hypothesis),
                    Record::Evidence(Box::new(input.evidence.clone())),
                    statement(&input.statement),
                    Record::Inventory(input.inventory.clone()),
                    Record::Fix(input.fix.clone()),
                    Record::SystemCheck(input.system_check.clone()),
                    Record::PlanComparison(input.plan_comparison.clone()),
                ];
                records.extend(input.drafts.iter().cloned().map(Record::Drafts));
                records.extend(input.publish.iter().cloned().map(Record::Publish));
                records.extend(input.monitor.iter().map(monitor));
                records.extend(input.compare.iter().cloned().map(Record::Compare));
                records
            }
        }
    }
}
