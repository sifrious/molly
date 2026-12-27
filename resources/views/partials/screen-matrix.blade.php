@php
    $personas = array_values(array_unique(array_column($screen['captures'], 'persona')));
    $cells = collect($screen['captures'])->where('persona', $persona)->groupBy(['state', 'viewport']);
    $viewports = collect($catalog->about['viewports'])->keyBy('key');
    foreach ($screen['captures'] as $item) {
        $viewports[$item['viewport']] ??= ['key' => $item['viewport'], 'width' => $item['width'] ?? 1440, 'height' => 1000];
    }
    $states = array_unique([...array_column($catalog->about['states'], 'key'), ...array_column($screen['captures'], 'state')]);
@endphp
<section class="stack">
    <h2 class="display-sm">Captures</h2>
    <nav class="row" aria-label="Persona">
        <span class="muted">Persona</span>
        @foreach($personas as $key)
        @php($choices = collect($screen['captures'])->where('persona', $key))
        @php($same = $choices->where('state', $selected['state'] ?? null)->where('viewport', $selected['viewport'] ?? null)->first())
        <a @class(['button', 'ghost' => $key !== $persona]) href="{{ $link($screen, $same ?? $catalog->best($choices->values()->all())) }}" @if($key === $persona) aria-current="true" @endif>{{ $catalog->personaName($key) }}</a>
        @endforeach
    </nav>
    <div class="table-wrap" tabindex="0" role="region" aria-label="Captures by state and viewport">
        <table class="ledger screen-matrix">
            <thead><tr><th scope="col">State</th>@foreach($viewports as $viewport)<th scope="col">{{ $viewport['key'] }}</th>@endforeach</tr></thead>
            <tbody>
                @foreach($states as $state)
                <tr>
                    <th scope="row">{{ $catalog->stateTitle($state) }}</th>
                    @foreach($viewports as $viewport)
                    <td>
                        @forelse($cells[$state][$viewport['key']] ?? [] as $capture)
                        <a class="screen-cell" style="--cell: {{ $viewport['width'] < 600 ? 110 : 240 }}px; --cell-small: {{ $viewport['width'] < 600 ? 80 : 124 }}px" href="{{ $link($screen, $capture) }}" @if($capture === $selected) aria-current="true" @endif>
                            @include('molly::partials.screen-frame', ['frame' => $viewport])
                            <span class="screen-label">{{ $capture === $selected ? 'Shown below' : 'Show' }}{{ $capture['number'] > 1 ? ' (URL '.$capture['number'].')' : '' }}</span>
                            <span class="muted">{{ $capture['http_status'] ? 'HTTP '.$capture['http_status'] : 'No HTTP status' }}</span>
                        </a>
                        @empty
                        <span class="muted">Not captured</span>
                        @endforelse
                    </td>
                    @endforeach
                </tr>
                @endforeach
            </tbody>
        </table>
    </div>
</section>
