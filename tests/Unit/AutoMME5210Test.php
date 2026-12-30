<?php

test('free Flux and Livewire are the default web UI surface', function () {
    $agents = file_get_contents(dirname(__DIR__, 2).'/AGENTS.md');

    expect($agents)
        ->toContain('free Flux + Livewire')
        ->toContain('default web UI')
        ->toContain('Filament')
        ->toContain('optional');
});

test('docs check keeps Filament and Flux Pro out of the required path', function () {
    $check = file_get_contents(dirname(__DIR__, 2).'/bin/molly-docs-check');

    expect($check)
        ->toContain('Filament')
        ->toContain('optional')
        ->toContain('Flux Pro');
});
