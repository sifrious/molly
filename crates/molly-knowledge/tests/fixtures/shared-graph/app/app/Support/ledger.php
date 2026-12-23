<?php

namespace App\Ledger;

class Entry
{
    public function total(): int
    {
        return (int) (new \App\Services\OrderReport(app()))->label();
    }
}

namespace App\Ledger\Archive;

use App\Ledger\Entry;

class OldEntry extends Entry
{
    public const CASE = 'old';

    public function copy(): Entry
    {
        return new Entry;
    }
}
