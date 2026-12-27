@php($board = $factory())
<header class="masthead">
    <div class="masthead-inner">
        <a class="wordmark" href="{{ route('molly.tasks.index') }}">MOLLY<em>.local</em></a>
        <nav aria-label="Molly">
            @foreach(\Sifrious\Molly\Http\Navigation::items() as $item)
            <a href="{{ $item['href'] }}" @if(url()->current() === $item['href']) aria-current="page" @endif>{{ $item['label'] }}</a>
            @endforeach
        </nav>
    </div>
</header>
<main id="content" class="page wide">
    <div class="head">
        <p class="kicker">{{ $board['total'] }} {{ $board['total'] === 1 ? 'card' : 'cards' }} in {{ $board['scope'] === null ? 'every workspace' : 'one workspace' }}</p>
        <h1 class="display">Factory</h1>
        <p class="lede">This page works without JavaScript. Read at {{ \Illuminate\Support\Carbon::createFromTimestampMs($board['observedAt'])->toDayDateTimeString() }} from {{ $board['cursor']['records'] }} saved records. Reload the page to read them again.</p>
    </div>
    @if($board['error'])<p class="notice errors" role="alert">{{ $board['error'] }}</p>@endif
    <nav aria-label="Workspace">
        <p><a href="{{ $board['allUrl'] }}" @if($board['scope'] === null) aria-current="true" @endif>Every workspace</a>
        @foreach($board['workspaces'] as $workspace)
        · <a href="{{ $workspace['url'] }}" @if($board['scope'] === $workspace['key']) aria-current="true" @endif>{{ $workspace['label'] }} ({{ $workspace['origin'] === 'task' ? 'saved tasks' : 'loop runs' }}, {{ $workspace['cards'] }})</a>
        @endforeach</p>
    </nav>
    @foreach($board['problems'] as $problem)<p class="notice" role="status">{{ $problem['text'] }}</p>@endforeach
    @foreach($board['states'] as $state)
    <section aria-labelledby="baseline-{{ $state['id'] }}">
        <div class="group-head"><h2 class="label" id="baseline-{{ $state['id'] }}">{{ $state['label'] }}</h2><span class="muted">{{ $state['count'] }}</span></div>
        <p class="soft">{{ $state['meaning'] }}</p>
        @if($state['cards'] === [])<p class="muted">No cards.</p>@endif
        <ul class="records">
            @foreach($state['cards'] as $card)
            <li>
                <span class="name"><a href="{{ $card['url'] }}">{{ $card['ticket'] ?? $card['localId'] }} {{ $card['title'] }}</a></span>
                <span class="value">{{ $card['phase'] ?? 'Phase unknown' }}</span>
                <span class="more-text">Attempt {{ $card['attempt'] ?? 'unknown' }}. Worker {{ $card['worker']['id'] ?? 'none' }}.@foreach($card['problems'] as $problem) {{ $problem['text'] }}@endforeach</span>
            </li>
            @endforeach
        </ul>
        @if($state['moreUrl'])<p><a href="{{ $state['moreUrl'] }}">Show all {{ $state['count'] }}</a></p>@endif
    </section>
    @endforeach
</main>
