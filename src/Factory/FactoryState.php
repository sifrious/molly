<?php

namespace Sifrious\Molly\Factory;

/**
 * Where a card is in the Factory. A state says what Molly's own records show about the work. The
 * status of a Linear ticket never sets it.
 */
enum FactoryState: string
{
    case Queued = 'queued';
    case Executing = 'executing';
    case NeedsYou = 'needs_you';
    case Verified = 'verified';
    case Failed = 'failed';
    case TechnicallyBlocked = 'technically_blocked';
    case Interrupted = 'interrupted';
    case Delivered = 'delivered';
    case StaleEvidence = 'stale_evidence';
    case Unknown = 'unknown';

    public function label(): string
    {
        return match ($this) {
            self::Queued => 'Queued',
            self::Executing => 'Executing',
            self::NeedsYou => 'Needs you',
            self::Verified => 'Verified',
            self::Failed => 'Failed',
            self::TechnicallyBlocked => 'Technically blocked',
            self::Interrupted => 'Interrupted',
            self::Delivered => 'Delivered',
            self::StaleEvidence => 'Stale evidence',
            self::Unknown => 'Unknown',
        };
    }

    /** What the state means, in one sentence. */
    public function meaning(): string
    {
        return match ($this) {
            self::Queued => 'Saved and waiting for a worker to claim it.',
            self::Executing => 'A worker holds a live lease and is working on it.',
            self::NeedsYou => 'A question only a person can answer is open.',
            self::Verified => 'The required checks passed and the receipt matches the current records.',
            self::Failed => 'The last attempt ended with a failed check or an error, or a person rejected the change.',
            self::TechnicallyBlocked => 'Molly could not start or check the work. No person was asked anything.',
            self::Interrupted => 'The attempt stopped before it finished: a person stopped it, or its worker is gone.',
            self::Delivered => 'A merge is on record for the verified change.',
            self::StaleEvidence => 'A passing receipt exists, but the records it covers changed afterwards.',
            self::Unknown => 'The records are missing, damaged or not understood, so no state is claimed.',
        };
    }

    /** The four lanes of the board. Every other state has its own section below them. */
    public function isLane(): bool
    {
        return in_array($this, [self::Queued, self::Executing, self::NeedsYou, self::Verified], true);
    }
}
