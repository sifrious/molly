<?php

function bad_in_array(array $names): int
{
    $hits = 0;
    foreach ($names as $index => $name) {
        // ruleid: molly-quadratic-search-in-loop-php
        if (in_array($name, $names, true)) {
            $hits++;
        }
    }

    return $hits;
}

function bad_array_search(array $names): array
{
    $out = [];
    foreach ($names as $index => $name) {
        // ruleid: molly-quadratic-search-in-loop-php
        $out[] = array_search($name, $names);
    }

    return $out;
}

function ok_other_array(array $names, array $seen): int
{
    $hits = 0;
    foreach ($names as $index => $name) {
        // ok: molly-quadratic-search-in-loop-php
        if (in_array($name, $seen, true)) {
            $hits++;
        }
    }

    return $hits;
}

function ok_flipped(array $names): int
{
    $set = array_flip($names);
    $hits = 0;
    foreach ($names as $index => $name) {
        // ok: molly-quadratic-search-in-loop-php
        if (isset($set[$name])) {
            $hits++;
        }
    }

    return $hits;
}

function ok_outside_loop(array $names): bool
{
    // ok: molly-quadratic-search-in-loop-php
    return in_array('a', $names, true);
}

function bad_value_only_loop(array $items): int
{
    $hits = 0;
    foreach ($items as $item) {
        // ruleid: molly-quadratic-search-in-loop-php
        if (in_array($item, $items, true)) {
            $hits++;
        }
    }

    return $hits;
}

function bad_by_reference_loop(array $items): void
{
    foreach ($items as &$item) {
        // ruleid: molly-quadratic-search-in-loop-php
        $item = array_search($item, $items);
    }
}

function ok_value_only_other_array(array $items, array $seen): int
{
    $hits = 0;
    foreach ($items as $item) {
        // ok: molly-quadratic-search-in-loop-php
        if (in_array($item, $seen, true)) {
            $hits++;
        }
    }

    return $hits;
}
