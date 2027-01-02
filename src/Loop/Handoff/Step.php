<?php

namespace Sifrious\Molly\Loop\Handoff;

/**
 * The twelve steps of the loop, in order, and the classes of the documents each one receives
 * and hands on.
 *
 * Mirrors `Step` in `crates/molly-loop/src/step.rs`. The values are the `step` tags of the
 * envelopes in resources/contracts/molly-loop/steps.
 */
enum Step: string
{
    case Hypothesis = 'hypothesis';
    case Evidence = 'evidence';
    case Statement = 'statement';
    case Inventory = 'inventory';
    case Fix = 'fix';
    case SystemCheck = 'system_check';
    case PlanComparison = 'plan_comparison';
    case Drafts = 'drafts';
    case Publish = 'publish';
    case Monitor = 'monitor';
    case Compare = 'compare';
    case FollowUp = 'follow_up';

    /** @return class-string<StepInput> */
    public function input(): string
    {
        return match ($this) {
            self::Hypothesis => HypothesisInput::class,
            self::Evidence => EvidenceInput::class,
            self::Statement => StatementInput::class,
            self::Inventory => InventoryInput::class,
            self::Fix => FixInput::class,
            self::SystemCheck => SystemCheckInput::class,
            self::PlanComparison => PlanComparisonInput::class,
            self::Drafts => DraftsInput::class,
            self::Publish => PublishInput::class,
            self::Monitor => MonitorInput::class,
            self::Compare => CompareInput::class,
            self::FollowUp => FollowUpInput::class,
        };
    }

    /** @return class-string<StepOutput> */
    public function output(): string
    {
        return match ($this) {
            self::Hypothesis => HypothesisOutput::class,
            self::Evidence => EvidenceOutput::class,
            self::Statement => StatementOutput::class,
            self::Inventory => InventoryOutput::class,
            self::Fix => FixOutput::class,
            self::SystemCheck => SystemCheckOutput::class,
            self::PlanComparison => PlanComparisonOutput::class,
            self::Drafts => DraftsOutput::class,
            self::Publish => PublishOutput::class,
            self::Monitor => MonitorOutput::class,
            self::Compare => CompareOutput::class,
            self::FollowUp => FollowUpOutput::class,
        };
    }
}
