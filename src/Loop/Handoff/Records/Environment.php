<?php

namespace Sifrious\Molly\Loop\Handoff\Records;

use Sifrious\Molly\Loop\Handoff\ListOf;
use Sifrious\Molly\Loop\Handoff\MapOf;
use Sifrious\Molly\Loop\Handoff\MirrorsRust;

/**
 * What another actor needs to repeat the run.
 *
 * Mirrors `Environment` in `crates/molly-loop/src/manifest.rs`.
 */
final readonly class Environment
{
    use MirrorsRust;

    public function __construct(
        public string $commit = '',
        public ?Level $level = null,
        #[MapOf('string')]
        public array $versions = [],
        #[MapOf('string')]
        public array $configuration = [],
        public string $seedData = '',
        public string $actor = '',
        public ?string $device = null,
        public string $replayCommand = '',
        #[ListOf('string')]
        public array $secrets = [],
        #[ListOf('string')]
        public array $differsFromReal = [],
    ) {}
}
