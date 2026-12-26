@if($capture && $capture['image'])
<span @class(['screen-frame', 'narrow' => ($frame ?? null) === null && $capture['width'] && $capture['width'] < 600]) @isset($frame) style="aspect-ratio: {{ $frame['width'] }} / {{ $frame['height'] }}" @endisset><img src="{{ $image($capture) }}" width="{{ $capture['width'] ?? 1440 }}" height="{{ $capture['height'] ?? 1000 }}" loading="lazy" decoding="async" alt="{{ $screen['name'] }}{{ $screen['variant'] ? ' ('.$screen['variant'].')' : '' }}, state {{ $catalog->stateTitle($capture['state']) }}, {{ $capture['viewport'] }} viewport"></span>
@else
<span class="screen-frame empty" @isset($frame) style="aspect-ratio: {{ $frame['width'] }} / {{ $frame['height'] }}" @endisset>
    @if($capture && $capture['image_sha256'])
    <b>Image missing</b><span>The catalogue lists an image that is not in .molly/screens/images.</span>
    @else
    <b>{{ isset($frame) ? 'No image' : \Sifrious\Molly\Screens\ScreenCatalog::label($screen['status']) }}</b><span>{{ $capture['error'] ?? $screen['reason'] ?? 'No image or reason was recorded.' }}</span>
    @endif
</span>
@endif
