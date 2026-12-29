<?php

use App\Support\Invoice;
use App\Support\Tax;

it('has the right rate', function () {
    expect(Tax::PERCENT)->toBe(21);
});

it('adds the tax', function () {
    expect(Invoice::total(1000))->toBe(1210);
});
