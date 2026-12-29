<?php

use App\Support\Pages;

it('finds the last page', function (int $items, int $perPage, int $last) {
    expect(Pages::last($items, $perPage))->toBe($last);
})->with([
    'empty' => [0, 10, 1],
    'one item' => [1, 10, 1],
    'exactly full' => [20, 10, 2],
    'one more' => [21, 10, 3],
]);
