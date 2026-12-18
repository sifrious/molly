<?php

namespace Sifrious\Molly\Execution;

use DateTimeImmutable;
use DateTimeZone;
use RuntimeException;
use Sifrious\Molly\Contracts\ExecutionTargetKind;
use Sifrious\Molly\Contracts\ExecutionTargetSnapshot;

final class SandboxCapability
{
    public function __construct(private Sandbox $sandbox) {}

    /** The isolation this host gives, or none when Molly would refuse to run. */
    private function isolation(): Isolation
    {
        try {
            return $this->sandbox->isolation();
        } catch (RuntimeException) {
            return Isolation::None;
        }
    }

    /** Whether the writer and Pest run isolated on this host; allow_unsafe is no isolation. */
    public function available(): bool
    {
        return $this->isolation() !== Isolation::None;
    }

    public function snapshot(): ExecutionTargetSnapshot
    {
        $isolation = $this->isolation();
        $available = $isolation !== Isolation::None;

        return new ExecutionTargetSnapshot(
            ExecutionTargetKind::Local,
            'local',
            $available ? ['sandbox_profile', 'workspace_mapping'] : ['workspace_mapping'],
            $available,
            'local',
            new DateTimeImmutable('now', new DateTimeZone('UTC')),
            match ($isolation) {
                Isolation::Landlock => 'This host isolates writer and verifier processes with Landlock and a network namespace.',
                Isolation::Container => 'This host isolates writer and verifier processes in a Linux container of the image '.$this->sandbox->image().', with Landlock inside.',
                Isolation::None => 'This host cannot supply a writer and verifier sandbox.',
            },
        );
    }
}
