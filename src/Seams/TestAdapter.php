<?php

namespace Sifrious\Molly\Seams;

interface TestAdapter
{
    public function renderCase(array $case, bool $baseline = false): string;

    /**
     * @return array{seam: string, cases: list<array{id: string, caller: string, fixture: string, assertion: string, red_reason: string}>}
     */
    public function manifest(array $contract): array;
}
