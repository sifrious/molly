<?php

namespace Sifrious\Molly\Execution;

use RuntimeException;

/** What holds back the code that a run starts: the writer of the proposal and Pest. */
enum Isolation: string
{
    case Landlock = 'landlock';
    case Container = 'container';
    case None = 'none';

    /** Choose how a run is isolated: an image wins over allow_unsafe. */
    public static function choose(string $image, bool $landlock, bool $allowUnsafe): self
    {
        return match (true) {
            $image !== '' => self::Container,
            $allowUnsafe => self::None,
            $landlock => self::Landlock,
            default => throw new RuntimeException('SANDBOX_UNAVAILABLE: Molly cannot isolate the writer and Pest verifier on this host. Do not run the safe workflow here.'),
        };
    }

    /**
     * The sentence about a Pest result that every report uses. A run of an earlier
     * version has no isolation recorded, and the sentence never calls it isolated.
     *
     * @param  array<string, mixed>  $verification
     */
    public static function pest(array $verification): string
    {
        $status = $verification['status'] ?? null;

        if (! in_array($status, ['passed', 'failed'], true)) {
            return 'Pest did not run.';
        }

        $isolationValue = $verification['isolation'] ?? null;
        $isolation = is_string($isolationValue) ? self::tryFrom($isolationValue) : null;

        return match ($isolation) {
            self::Landlock => 'Pest '.$status.' in the Landlock sandbox of this computer.',
            self::Container => 'Pest '.$status.' in a Linux container, with Landlock inside.',
            self::None => 'Pest '.$status.' without isolation: the code ran with your user\'s permissions.',
            default => 'Pest '.$status.'. Whether it was isolated is not recorded.',
        };
    }
}
