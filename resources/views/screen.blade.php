@extends('molly::layout')
@section('title', $screen['name'])
@section('head')
@include('molly::partials.screen-styles')
@endsection
@section('content')
@php
    $isRoute = $screen['kind'] === 'route';
    $index = route('molly.screens.index', ['workspace' => $workspace]);
    $full = fn (array $item): string => $item['name'].($item['variant'] ? ' ('.$item['variant'].')' : '');
@endphp
<nav class="screen-turn" aria-label="Screens">
    <a href="{{ $index }}">All screens</a>
    @if($previous)<a href="{{ $link($previous) }}" rel="prev">Previous: {{ $full($previous) }}</a>@endif
    @if($next)<a href="{{ $link($next) }}" rel="next">Next: {{ $full($next) }}</a>@endif
</nav>
<div class="head">
    <p class="kicker">{{ $isRoute ? 'Route' : 'Blade view' }}</p>
    <h1 class="display long" style="overflow-wrap: anywhere">{{ $screen['name'] }}</h1>
    @if($screen['variant'])<p class="lede">Variant: {{ $screen['variant'] }}</p>@endif
    <p class="row">@include('molly::partials.screen-chip', ['status' => $screen['status']])@if($screen['reason']) <span>{{ $screen['reason'] }}</span>@endif</p>
</div>
@unless($catalog->about['captured'])
<div class="notice" role="status"><p><strong>No browser has run yet.</strong> Run <code>{{ $catalog->command() }}</code> to capture the screens.</p></div>
@endunless
@if($isRoute)
@if($screen['captures'] === [])
<p class="notice">This screen has no captures.</p>
@else
@include('molly::partials.screen-matrix')
@if($selected)
@include('molly::partials.screen-capture')
@else
<p class="notice" role="status">No capture matches {{ implode(', ', array_map(fn (string $key, string $value): string => $key.' "'.$value.'"', array_keys($wanted), $wanted)) }}. Choose one from the table.</p>
@endif
@endif
@endif
<section class="plate">
    <div class="plate-head"><h2 class="label">{{ $isRoute ? 'Route' : 'View' }} details</h2></div>
    <div class="plate-body"><dl>
        @if($isRoute)
        <dt>URI</dt><dd>{{ $screen['uri'] === null ? 'Not recorded' : '/'.ltrim($screen['uri'], '/') }}</dd>
        <dt>Route name</dt><dd>{{ $screen['name'] }}</dd>
        <dt>Action</dt><dd style="overflow-wrap: anywhere">{{ $screen['action'] ?? 'Not recorded' }}</dd>
        <dt>Middleware</dt><dd style="overflow-wrap: anywhere">{{ implode(', ', $screen['middleware']) ?: 'None recorded' }}</dd>
        <dt>Views rendered</dt>
        <dd style="overflow-wrap: anywhere">@forelse($screen['views'] as $name)@php($view = $catalog->view($name))@if($view)<a href="{{ $link($view) }}">{{ $name }}</a>@else{{ $name }}@endif{{ $loop->last ? '' : ', ' }}@empty None recorded @endforelse</dd>
        @endif
        @if(! $isRoute || $screen['source_file'])
        <dt>Source file</dt><dd style="overflow-wrap: anywhere">{{ $screen['source_file'] ?? 'Not recorded' }}</dd>
        @endif
    </dl></div>
</section>
@if($isRoute)
<div class="columns" style="grid-template-columns: repeat(auto-fit, minmax(min(100%, 320px), 1fr))">
    <section class="plate"><div class="plate-head"><h2 class="label">Links to</h2></div><div class="plate-body">@include('molly::partials.screen-links', ['ids' => $screen['links_to'], 'none' => 'No links to other screens were recorded.'])</div></section>
    <section class="plate"><div class="plate-head"><h2 class="label">Linked from</h2></div><div class="plate-body">@include('molly::partials.screen-links', ['ids' => $screen['linked_from'], 'none' => 'No links from other screens were recorded.'])</div></section>
</div>
@else
<section class="stack">
    <h2 class="display-sm">Screens that render this view</h2>
    @if($renderedBy === [])
    <p class="muted">No captured screen rendered this view.</p>
    @else
    <ul class="screen-grid">
        @foreach($renderedBy as $route)
        @include('molly::partials.screen-tile', ['screen' => $route, 'captures' => $catalog::capturesRendering($route, $screen) ?: $route['captures'], 'linkCapture' => true])
        @endforeach
    </ul>
    @endif
</section>
@endif
@endsection
