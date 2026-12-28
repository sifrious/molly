<?php

use App\Support\Initials;

it('takes one letter from each word', function () {
    expect(Initials::of('ada lovelace'))->toBe('A.L.');
});

it('ignores extra spaces', function () {
    expect(Initials::of('  grace   hopper '))->toBe('G.H.');
});

it('gives nothing for an empty name', function () {
    expect(Initials::of(''))->toBe('');
});
