<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * Mirrors `Authority::Ticket` in `crates/molly-loop/src/triage.rs`.
 * Its `kind` is `ticket`.
 */
final readonly class TicketAuthority implements Authority
{
    use MirrorsRust;

    public const VARIANT = 'ticket';

    public function __construct(
        public string $reference,
    ) {}
}
