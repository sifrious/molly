<?php

use Inertia\Testing\AssertableInertia as Assert;

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('molly.tickets.snapshot', __DIR__.'/../Fixtures/TicketGraph/snapshot.json');
    config()->set('molly.tickets.curated', __DIR__.'/../Fixtures/TicketGraph/curated.json');
});

it('hides the ticket screens unless the local UI is enabled', function () {
    config()->set('molly.ui.enabled', false);

    $this->get('/molly/tickets')->assertNotFound();
    $this->get('/molly/assets/assets/missing.css')->assertNotFound();
});

it('refuses the ticket screens and assets to a remote client', function (string $path) {
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.1'])->get($path)->assertForbidden();
})->with(['/molly/tickets', '/molly/tickets/milestones', '/molly/tickets/T-2', '/molly/assets/assets/missing.css']);

it('renders the ticket tracker with the critical path selected', function () {
    $this->get('/molly/tickets')
        ->assertOk()
        ->assertSee('molly/assets/assets/', false)
        ->assertSee('rel="preload"', false)
        ->assertInertia(fn (Assert $page) => $page
            ->component('Tickets/Index', false)
            ->where('graph.critical', ['T-2', 'T-3', 'T-7'])
            ->where('graph.counts.blocked', 3)
            ->where('selected', 'T-3')
            ->where('ticketsUrl', fn (string $url) => str_ends_with($url, '/molly/tickets'))
            ->where('nav', fn ($nav) => collect($nav)->pluck('label')->all() === ['Needs you', 'Upcoming', 'Tickets', 'Milestones', 'Tasks', 'Factory', 'Project graph', 'Loop Studio', 'Status', 'Readiness', 'Plans', 'Change impact', 'Learn', 'Phone components', 'Screens']));
});

it('selects the ticket named in the query string', function () {
    $this->get('/molly/tickets?ticket=T-5')
        ->assertInertia(fn (Assert $page) => $page->component('Tickets/Index', false)->where('selected', 'T-5'));

    $this->get('/molly/tickets?ticket=NOPE-1')
        ->assertInertia(fn (Assert $page) => $page->where('selected', 'T-3'));
});

it('renders the milestone lanes', function () {
    $this->get('/molly/tickets/milestones')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('Tickets/Milestones', false)
            ->has('graph.milestones', 2)
            ->has('graph.edges', 4));
});

it('renders one ticket record and refuses unknown keys', function () {
    $this->get('/molly/tickets/T-2')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('Tickets/Show', false)
            ->where('ticketKey', 'T-2')
            ->where('pullRequestUrl', 'https://github.com/sifrious/molly/pull/'));

    $this->get('/molly/tickets/T-99')->assertNotFound();
});

it('explains a missing ticket map instead of failing', function () {
    config()->set('molly.tickets.snapshot', sys_get_temp_dir().'/molly-no-snapshot.json');

    $this->get('/molly/tickets')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('Tickets/Unavailable', false)
            ->where('error', fn (string $error) => str_starts_with($error, 'TICKET_GRAPH_MISSING:')));
});

it('serves built assets and the bundled fonts from the package', function () {
    $manifest = json_decode(file_get_contents(__DIR__.'/../../resources/dist/.vite/manifest.json'), true);
    $font = $manifest['node_modules/@fontsource/playfair-display/files/playfair-display-latin-900-italic.woff2']['file'];
    $style = $manifest['resources/js/app.jsx']['css'][0];

    $this->get('/molly/assets/'.$font)->assertOk()->assertHeader('Content-Type', 'font/woff2');
    $this->get('/molly/assets/'.$style)->assertOk()->assertHeader('Content-Type', 'text/css; charset=utf-8');
});

it('refuses asset paths outside the build', function (string $path) {
    $this->get('/molly/assets/'.$path)->assertNotFound();
})->with([
    'parent directory' => ['../../composer.json'],
    'encoded parent' => ['assets/%2e%2e/%2e%2e/composer.json'],
    'manifest' => ['.vite/manifest.json'],
    'unknown type' => ['assets/app.php'],
]);
