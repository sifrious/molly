<?php

namespace Sifrious\Molly;

use RuntimeException;

/**
 * A model proposal that failed validation. The summary holds the digest of the
 * JSON-encoded proposal and each proposed path with its content size in bytes,
 * never the file contents. RunTask stores it as report['rejected_proposal'].
 */
class RejectedProposal extends RuntimeException
{
    /**
     * @param  array{sha256: string, files: list<array{path: ?string, bytes: ?int}>}  $summary
     */
    public function __construct(string $message, public readonly array $summary)
    {
        parent::__construct($message);
    }
}
