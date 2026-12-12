<?php

use Illuminate\Foundation\Testing\RefreshDatabase;
use Inertia\Testing\AssertableInertia as Assert;
use Sifrious\Molly\Tickets\LinearSnapshot;

uses(RefreshDatabase::class);

beforeEach(function () {
    config()->set('app.key', 'base64:'.base64_encode(str_repeat('a', 32)));
    config()->set('session.driver', 'array');
    config()->set('molly.ui.enabled', true);
    config()->set('molly.tickets.project', __DIR__.'/../Fixtures/LinearProject/project.json');
});

it('shows the upcoming tickets grouped by epic', function () {
    $this->get('/molly/tickets/upcoming')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('Tickets/Upcoming', false)
            ->has('upcoming.epics', 3)
            ->where('upcoming.next.0', 'T-13')
            ->where('nav.0.label', 'Upcoming'));
});

it('refuses the upcoming tickets to a remote client', function () {
    $this->withServerVariables(['REMOTE_ADDR' => '203.0.113.1'])->get('/molly/tickets/upcoming')->assertForbidden();
});

it('explains how to write the project snapshot when it is missing', function () {
    config()->set('molly.tickets.project', '/nowhere/project.json');

    $this->get('/molly/tickets/upcoming')
        ->assertOk()
        ->assertInertia(fn (Assert $page) => $page
            ->component('Tickets/UpcomingUnavailable', false)
            ->where('path', '/nowhere/project.json')
            ->where('error', fn (string $error) => str_starts_with($error, 'TICKET_GRAPH_MISSING:')));
});

it('links the tasks page to the upcoming tickets only when a project snapshot exists', function () {
    $this->get('/molly')->assertOk()->assertSee('/molly/tickets/upcoming', false);

    config()->set('molly.tickets.project', '/nowhere/project.json');

    $this->get('/molly')->assertOk()->assertDontSee('/molly/tickets', false);
});

it('finds the default snapshot when the server has no HOME, as under artisan serve', function () {
    config()->set('molly.tickets.project', null);
    $saved = ['HOME' => getenv('HOME'), 'MOLLY_HOME' => getenv('MOLLY_HOME')];

    try {
        putenv('MOLLY_HOME');
        putenv('HOME');
        $withoutHome = LinearSnapshot::projectPath();
        putenv('MOLLY_HOME=/srv/molly/');
        $withMollyHome = LinearSnapshot::projectPath();
    } finally {
        foreach ($saved as $name => $value) {
            putenv($value === false ? $name : $name.'='.$value);
        }
    }

    expect($withoutHome)->toBe(posix_getpwuid(posix_geteuid())['dir'].'/.molly/linear/project.json')
        ->and($withMollyHome)->toBe('/srv/molly/linear/project.json');
});
