<?php

use App\Ledger\Entry;

it('totals an entry', function () {
    expect(app(Entry::class)->total())->toBe(0);
    expect((new Entry)->total())->toBe(0);
    expect(fn () => app(\App\Services\OrderReport::class)->label())->toThrow(\Acme\Missing::class);
});
