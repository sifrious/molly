<main id="content" class="page">
    <p><a href="{{ $card['boardUrl'] }}">Back to the Factory</a></p>
    <div class="head">
        <p class="kicker">{{ $card['ticket'] ?? $card['localId'] }} · {{ $card['stateLabel'] }}</p>
        <h1 class="display">{{ $card['title'] }}</h1>
        <p class="lede">{{ $card['meaning'] }}</p>
    </div>
    @foreach($card['problems'] as $problem)<p class="notice" role="status">{{ $problem['text'] }}</p>@endforeach
    <ul class="records">
        <li><span class="name">Task</span><span class="value">{{ $card['taskId'] }}</span></li>
        <li><span class="name">Run</span><span class="value">{{ $card['runId'] ?? 'No attempt yet' }}</span></li>
        <li><span class="name">Attempt</span><span class="value">{{ $card['attempt'] ?? 'Unknown' }}</span></li>
        <li><span class="name">Workspace</span><span class="value">{{ $card['workspace'] }}</span></li>
        <li><span class="name">Worker</span><span class="value">{{ $card['workerLease']['id'] ?? 'None' }}</span></li>
        <li><span class="name">Approval</span><span class="value">{{ $card['approval'] ?? 'None' }}</span></li>
    </ul>
    @if($card['review'])
    <h2 class="label">Review</h2>
    <ul class="records">
        <li><span class="name">Candidate</span><span class="value">{{ $card['review']['candidate'] ?? 'Not in the inbox' }}</span></li>
        <li><span class="name">Run</span><span class="value">{{ $card['review']['runId'] }}</span></li>
        <li><span class="name">Digest</span><span class="value">{{ $card['review']['digest'] ?? 'Unknown' }}</span></li>
        @if($card['review']['terminal'] && $card['review']['authority'] !== 'web')<li><span class="name">Run in a terminal</span><span class="value"><code>{{ $card['review']['terminal'] }}</code></span></li>@endif
        @if($card['review']['inboxUrl'])<li><span class="name">Decide</span><span class="value"><a href="{{ $card['review']['inboxUrl'] }}">Open the inbox item</a></span></li>@endif
    </ul>
    @endif
    <h2 class="label">Evidence by digest</h2>
    @if($card['artifacts'] === [])<p class="muted">No evidence is on record.</p>@endif
    <ul class="records">
        @foreach($card['artifacts'] as $artifact)
        <li><span class="name">{{ str_replace('_', ' ', $artifact['kind']) }} {{ $artifact['ref'] }}</span><span class="value">{{ $artifact['digest'] ?? 'No digest' }}</span></li>
        @endforeach
    </ul>
    <h2 class="label">Other pages</h2>
    <ul>@foreach($card['links'] as $link)<li><a href="{{ $link['url'] }}">{{ $link['label'] }}</a></li>@endforeach</ul>
</main>
