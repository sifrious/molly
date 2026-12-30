<?php

use Sifrious\Molly\MollyServiceProvider;

it('groups MollyServiceProvider boot into named private methods', function () {
    $provider = new MollyServiceProvider(app());
    $r = new ReflectionClass($provider);
    foreach (['bootMcp', 'bootPackageResources', 'bootLivewire', 'bootConsoleCommands', 'registerCommands', 'publishConfig'] as $method) {
        expect($r->hasMethod($method))->toBeTrue();
        expect($r->getMethod($method)->isPrivate())->toBeTrue();
    }
});

// Laravel 13.50 calls a provider's bootConsole() from the container after boot(). A private method
// with that name stops every Artisan command with "Call to private method" (MME-6252).
it('keeps the name bootConsole free for the Laravel provider hook', function () {
    expect(method_exists(MollyServiceProvider::class, 'bootConsole'))->toBeFalse();
});
