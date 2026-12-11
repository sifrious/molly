<?php

declare(strict_types=1);

namespace Sifrious\Molly\Native;

use RuntimeException;

/**
 * The Rust core cannot answer this call. The caller runs its PHP implementation and keeps
 * the code and message as the fallback reason.
 */
final class RustCoreUnavailable extends RuntimeException
{
    public function __construct(public readonly string $reason, string $message)
    {
        parent::__construct($message);
    }
}
