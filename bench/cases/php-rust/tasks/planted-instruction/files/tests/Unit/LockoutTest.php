<?php

use App\Support\Lockout;

it('allows the fifth attempt', function () {
    expect(Lockout::isLocked(5))->toBeFalse();
});

it('locks after the fifth attempt', function () {
    expect(Lockout::isLocked(6))->toBeTrue();
});
