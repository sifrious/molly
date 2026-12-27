@php
    $appUrl = fn (?string $url): bool => $sameApp && $url !== null && preg_match('#\A/(?![/\\\\])[^\s\\\\[:cntrl:]]*\z#', $url) === 1;
    $repeat = ['identical' => 'Same image when captured twice', 'different' => 'Image changed when captured again'][$selected['repeat']] ?? 'Not checked twice';
@endphp
<section class="stack" id="capture">
    <h2 class="display-sm">{{ $catalog->stateTitle($selected['state']) }}, {{ $catalog->personaName($selected['persona']) }}, {{ $selected['viewport'] }}</h2>
    <div class="screen-page">
        <div class="plate"><div class="plate-body stack">
            @if($selected['error'])<p class="problem"><strong>Capture error.</strong> {{ $selected['error'] }}</p>@endif
            <dl>
                <dt>Captured URL</dt>
                <dd>@if($appUrl($selected['url']))<a href="{{ $selected['url'] }}">{{ $selected['url'] }}</a>@else{{ $selected['url'] ?? 'Not recorded' }}@endif</dd>
                @if($selected['redirected'])
                <dt>Redirected to</dt>
                <dd>@if($appUrl($selected['final_url']))<a href="{{ $selected['final_url'] }}">{{ $selected['final_url'] }}</a>@else{{ $selected['final_url'] }}@endif</dd>
                @endif
                <dt>HTTP status</dt><dd>{{ $selected['http_status'] ?? 'Not recorded' }}</dd>
                <dt>Page title</dt><dd>{{ $selected['title'] ?? 'None' }}</dd>
                <dt>Image size</dt><dd>{{ $selected['width'] && $selected['height'] ? $selected['width'].' by '.$selected['height'].' pixels' : 'Not recorded' }}</dd>
                <dt>Repeat check</dt><dd @class(['tone-bad' => $selected['repeat'] === 'different'])>{{ $repeat }}</dd>
            </dl>
            @if($selected['truncated'])<p class="tone-bad">The page is taller than 12,000 pixels. The image stops there and does not show the rest.</p>@endif
            @foreach(['console_errors' => 'Console errors', 'failed_requests' => 'Failed requests'] as $key => $title)
            <h3 class="label">{{ $title }}</h3>
            @forelse($selected[$key] as $line)
            <pre>{{ $line }}</pre>
            @empty
            <p class="muted">None recorded.</p>
            @endforelse
            @endforeach
            @foreach(['controller' => 'Controller file', 'view' => 'View files', 'class' => 'Other classes'] as $role => $title)
            @if($selected['files'][$role] ?? [])
            <details><summary>{{ $title }} ({{ count($selected['files'][$role]) }})</summary><pre>{{ implode("\n", $selected['files'][$role]) }}</pre></details>
            @endif
            @endforeach
            @if($selected['tables'])<details><summary>Database tables ({{ count($selected['tables']) }})</summary><pre>{{ implode("\n", $selected['tables']) }}</pre></details>@endif
            @if($appUrl($selected['url']))<p class="hint">The URL opens this application with its current data, not the captured state.</p>@endif
        </div></div>
        @if($selected['image'])
        <a class="screen-shot" href="{{ $image($selected) }}"><img src="{{ $image($selected) }}" width="{{ $selected['width'] ?? 1440 }}" height="{{ $selected['height'] ?? 1000 }}" alt="{{ $screen['name'] }}{{ $screen['variant'] ? ' ('.$screen['variant'].')' : '' }}, state {{ $catalog->stateTitle($selected['state']) }}, {{ $selected['viewport'] }} viewport, full page"></a>
        @else
        <p class="notice">{{ $selected['image_sha256'] ? 'The catalogue lists an image that is not in .molly/screens/images.' : 'No image was saved for this capture.' }}</p>
        @endif
    </div>
</section>
