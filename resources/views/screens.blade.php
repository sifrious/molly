@extends('molly::layout')
@use('Illuminate\Support\Str')
@section('title', 'Screens')
@section('head')
@include('molly::partials.screen-styles')
@endsection
@section('content')
@if($catalog->problem)
@php
    $heading = ['workspace' => 'The workspace cannot be read', 'missing' => 'No catalogue yet', 'unreadable' => 'The catalogue cannot be read', 'schema' => 'The catalogue has the wrong format'][$catalog->problem];
@endphp
<div class="head">
    <p class="kicker">Screens</p>
    <h1 class="display long">{{ $heading }}</h1>
</div>
<section class="plate">
    <div class="plate-head"><h2 class="label">{{ $catalog->problem === 'missing' ? 'Create the catalogue' : 'What went wrong' }}</h2></div>
    <div class="plate-body stack">
        <p style="overflow-wrap: anywhere">{{ $catalog->message }}</p>
        @if($catalog->problem === 'workspace')
        <p>Correct the workspace below.</p>
        @else
        <p>{{ $catalog->problem === 'missing' ? 'Run this command to capture the screens of this workspace:' : 'Check that the file can be read, or run this command to write the catalogue again:' }}</p>
        <pre><code>{{ $catalog->command() }}</code></pre>
        @endif
    </div>
</section>
@include('molly::partials.screen-workspace')
@else
@php
    $about = $catalog->about;
    $total = count($catalog->routes);
    $totalViews = count($catalog->views);
    $number = fn (string $status): int => $counts['status'][$status] ?? 0;
    $query = fn (array $values): string => route('molly.screens.index', ['workspace' => $workspace, ...$values]);
    $labels = $catalog::FILTERS;
    $shown = fn (string $filter, string $value): string => $options[$filter][$value] ?? $value;
@endphp
<div class="head">
    <p class="kicker">{{ $counts['routes'] }} {{ Str::plural('route', $counts['routes']) }} · {{ $total }} {{ Str::plural('screen', $total) }} · {{ $totalViews }} Blade {{ Str::plural('view', $totalViews) }}</p>
    <h1 class="display">What each page <span class="mw-grad-word">looks like.</span></h1>
    <p class="lede">Screenshots of this workspace, taken from the states in its screen plan. A route can have more than one screen, such as a tab or an open menu.</p>
</div>
@unless($about['captured'])
<div class="notice" role="status">
    <p><strong>No browser has run yet.</strong> This list was built from the routes and views of the application. Run this command to capture the screens:</p>
    <pre><code>{{ $catalog->command() }}</code></pre>
</div>
@endunless
<section class="plate">
    <div class="plate-head rainbow"><h2 class="label">Summary</h2></div>
    <div class="plate-body stack screen-about">
        <ul class="screen-facts">
            <li><b>{{ $number('captured') }} of {{ $total }}</b> screens captured</li>
            <li><b>{{ $number('rendered') }} of {{ $totalViews }}</b> views rendered</li>
            <li><b>{{ $number('partial') }}</b> partly captured</li>
            <li><b>{{ $number('failed') }}</b> failed</li>
            <li><b>{{ $number('unreached') }}</b> not reached</li>
            <li><b>{{ $number('excluded') }}</b> excluded</li>
            <li><b>{{ $number('redirects') }}</b> {{ $number('redirects') === 1 ? 'redirects' : 'redirect' }}</li>
            <li><b>{{ $number('not_html') }}</b> not HTML</li>
            <li><b>{{ $counts['changed'] }}</b> {{ Str::plural('image', $counts['changed']) }} changed when captured again{{ $counts['changed'] ? ', on '.$counts['changed_screens'].' '.Str::plural('screen', $counts['changed_screens']) : '' }}</li>
        </ul>
        <p class="soft">Branch {{ $about['branch'] ?? 'not recorded' }}. Source commit <code title="{{ $about['commit'] }}">{{ $about['commit'] ? Str::limit($about['commit'], 12, '') : 'not recorded' }}</code>{{ $about['dirty'] ? ' with uncommitted changes' : '' }}. Clock set to {{ $about['clock'] ?? 'a time that was not recorded' }}.@if($about['confinement'] === 'none') The application ran without a sandbox.@elseif($about['confinement']) The application ran in {{ $about['confinement'] }}.@endif</p>
        <details>
            <summary>{{ count($about['states']) }} {{ Str::plural('state', count($about['states'])) }}: {{ implode(', ', array_column($about['states'], 'title')) ?: 'none recorded' }}</summary>
            <dl>
                @foreach($about['states'] as $state)
                <dt>{{ $state['title'] }}</dt>
                <dd>{{ $state['description'] ?? 'No description.' }} Signed in as: {{ implode(', ', array_column($state['personas'], 'name')) ?: 'not recorded' }}.</dd>
                @endforeach
            </dl>
        </details>
    </div>
</section>
<form class="plate" method="get" action="{{ route('molly.screens.index') }}" aria-label="Filter screens">
    <div class="plate-body field-row screen-filters">
        <input type="hidden" name="workspace" value="{{ $workspace }}">
        <div class="wide">
            <label for="q">Search name, URI or view</label>
            <input class="field" type="search" id="q" name="q" value="{{ $filters['q'] ?? '' }}">
        </div>
        @foreach($options as $filter => $values)
        <div>
            <label for="{{ $filter }}">{{ $labels[$filter] }}</label>
            <select class="field" id="{{ $filter }}" name="{{ $filter }}">
                <option value="">Any</option>
                @if(isset($filters[$filter]) && ! isset($values[$filters[$filter]]))<option value="{{ $filters[$filter] }}" selected>{{ $filters[$filter] }}</option>@endif
                @foreach($values as $value => $text)
                <option value="{{ $value }}" @selected(($filters[$filter] ?? null) === (string) $value)>{{ $text }}</option>
                @endforeach
            </select>
        </div>
        @endforeach
        <div class="row">
            <button class="button" type="submit">Filter</button>
            @if($filters)<a href="{{ $query([]) }}">Clear filters</a>@endif
            <span class="soft">Showing {{ count($routes) }} of {{ $total }} {{ Str::plural('screen', $total) }} and {{ count($views) }} of {{ $totalViews }} Blade {{ Str::plural('view', $totalViews) }}</span>
        </div>
    </div>
</form>
@if($filters && count($routes) + count($views) === 0)
<section class="notice" role="status">
    <h2 class="label">Nothing matches</h2>
    <ul>
        @foreach($blockers as $blocker)
        @if($blocker['alone'] === 0)
        <li>{{ $labels[$blocker['filter']] }} "{{ $shown($blocker['filter'], $blocker['value']) }}" matches nothing in this catalogue.</li>
        @endif
        @endforeach
        @unless(in_array(0, array_column($blockers, 'alone'), true))
        <li>Each filter matches something alone, but nothing matches all of them.</li>
        @endunless
        @foreach($blockers as $blocker)
        @if($blocker['without'] > 0)
        <li><a href="{{ $query(array_diff_key($filters, [$blocker['filter'] => true])) }}">Remove {{ $labels[$blocker['filter']] }} "{{ $shown($blocker['filter'], $blocker['value']) }}"</a> to show {{ $blocker['without'] }}.</li>
        @endif
        @endforeach
    </ul>
</section>
@else
<section class="groups">
    <h2 class="display-sm">Routes</h2>
    <div class="screen-groups">
    @forelse($groups as $group => $screens)
    <div @class(['several' => count($screens) > 1])>
        <div class="group-head"><h3 class="label" style="text-transform: none">{{ $group }}</h3><span class="muted">{{ count($screens) }}</span></div>
        <ul class="screen-grid">
            @foreach($screens as $screen)
            @include('molly::partials.screen-tile', ['captures' => $catalog->captures($screen, $filters), 'linkCapture' => isset($filters['state']) || isset($filters['persona']) || isset($filters['viewport'])])
            @endforeach
        </ul>
    </div>
    @empty
    <p class="muted">{{ $filters ? 'No route matches these filters.' : 'The catalogue lists no routes.' }}</p>
    @endforelse
    </div>
</section>
<section class="groups">
    <h2 class="display-sm">Blade views</h2>
    @if(count($views) === 0)
    <p class="muted">{{ $filters ? 'No Blade view matches these filters.' : 'The catalogue lists no Blade views.' }}</p>
    @endif
    @foreach(['rendered' => 'Rendered by a captured screen', 'unrendered' => 'Not rendered by any captured screen'] as $status => $title)
    @php($rows = $views->filter(fn (array $view): bool => ($view['status'] === 'rendered') === ($status === 'rendered')))
    @if(count($rows))
    <div>
        <div class="group-head"><h3 class="label">{{ $title }}</h3><span class="muted">{{ count($rows) }}</span></div>
        <ul class="screen-links plate">
            @foreach($rows as $view)
            <li>
                <a href="{{ $link($view) }}">{{ $view['name'] }}</a> <span class="muted">{{ $view['source_file'] ?? 'Source file not recorded' }}</span>
                @if($status === 'rendered')
                <span class="block">Rendered by @foreach($view['linked_from'] as $id)@php($target = $catalog->route($id))@if($target)<a href="{{ $link($target) }}">{{ $id }}</a>@else{{ $id }}@endif{{ $loop->last ? '' : ', ' }}@endforeach{{ $view['linked_from'] === [] ? 'a screen that was not recorded' : '' }}</span>
                @elseif($view['reason'])
                <span class="block">{{ $view['reason'] }}</span>
                @endif
            </li>
            @endforeach
        </ul>
    </div>
    @endif
    @endforeach
</section>
@endif
@include('molly::partials.screen-workspace')
@endif
@endsection
