<?php

use Sifrious\Molly\Actions\CheckEnvironment;
use Sifrious\Molly\Actions\CheckSandbox;
use Sifrious\Molly\Classification\JevGate;
use Sifrious\Molly\Complexity\Clever;

it('injects CheckSandbox, Clever, and the Jev gate into CheckEnvironment', function () {
    $action = app(CheckEnvironment::class);
    $r = new ReflectionClass($action);

    $sandbox = $r->getProperty('checkSandbox');
    $sandbox->setAccessible(true);
    $clever = $r->getProperty('clever');
    $clever->setAccessible(true);

    $jev = $r->getProperty('jev');
    $jev->setAccessible(true);

    expect($sandbox->getValue($action))->toBeInstanceOf(CheckSandbox::class)
        ->and($clever->getValue($action))->toBeInstanceOf(Clever::class)
        ->and($jev->getValue($action))->toBeInstanceOf(JevGate::class);
});
