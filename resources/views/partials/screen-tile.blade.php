@use('Illuminate\Support\Str')
@php
    $capture = $catalog->best($captures);
    $states = count(array_unique(array_column($captures, 'state')));
    $viewports = count(array_unique(array_column($captures, 'viewport')));
    $changed = count($catalog::changed($captures));
    $errors = count(array_filter($captures, fn (array $item): bool => $item['error'] !== null || $item['http_status'] >= 400 || $item['console_errors'] !== [] || $item['failed_requests'] !== []));
@endphp
<li><a class="screen-tile" href="{{ $link($screen, ($linkCapture ?? false) ? $capture : null) }}">
    @include('molly::partials.screen-frame')
    <span class="screen-caption">
        <span class="screen-name">{{ $screen['name'] }}</span>
        @if($screen['variant'])<span>Variant: {{ $screen['variant'] }}</span>@endif
        <span class="muted">{{ $screen['uri'] === null ? 'No URI recorded' : '/'.ltrim($screen['uri'], '/') }}</span>
        @include('molly::partials.screen-chip', ['status' => $screen['status']])
        <span class="muted">{{ $captures === [] ? 'No captures' : $states.' '.Str::plural('state', $states).', '.$viewports.' '.Str::plural('viewport', $viewports) }}</span>
        @if($errors)<span class="tone-bad">{{ $errors }} {{ Str::plural('capture', $errors) }} with errors</span>@endif
        @if($changed)<span class="tone-bad">{{ $changed }} {{ Str::plural('image', $changed) }} changed when captured again</span>@endif
    </span>
</a></li>
