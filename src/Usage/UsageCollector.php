<?php

namespace Sifrious\Molly\Usage;

use DateTimeImmutable;

/**
 * Reads one source of provider usage. A collector only reads: local files, local
 * processes, a loopback API, or a free usage endpoint the person has opted into. It never
 * calls an endpoint that costs money.
 */
interface UsageCollector
{
    /**
     * @param  array<string, mixed>  $settings  The `usage` section of Molly's global settings.
     * @return list<ProviderUsage>
     */
    public function collect(DateTimeImmutable $now, array $settings): array;

    /**
     * Records to use when collect() throws. They must keep this collector's provider
     * ids and cost classes, and must not include the exception message: those often
     * contain absolute local paths.
     *
     * @param  array<string, mixed>  $settings
     * @return list<ProviderUsage>
     */
    public function failure(DateTimeImmutable $now, array $settings): array;
}
