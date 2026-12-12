@php
    $work = app(\Sifrious\Molly\Actions\ReadWork::class)->handle(ended: 1);
    $now = $work['running'][0] ?? null;
    $last = $work['ended'][0] ?? null;
    $ago = fn (?int $ms): string => $ms === null ? '' : \Illuminate\Support\Carbon::createFromTimestampMs($ms)->diffForHumans();
    $for = fn (?int $ms): string => $ms === null ? '' : \Illuminate\Support\Carbon::createFromTimestampMs($ms)->diffForHumans(syntax: \Carbon\CarbonInterface::DIFF_ABSOLUTE, parts: 2);
@endphp
<details class="molly-now" data-state="{{ $now === null ? 'idle' : 'running' }}">
    <summary>
        <span class="molly-now-dot" aria-hidden="true"></span>
        @if($now)
        <strong>Working on {{ $now['ticket']['key'] ?? ($now['source'] === 'task' ? 'a task' : 'a run') }}</strong>
        <span class="molly-now-line">{{ $now['doing'] }} · {{ $now['title'] }}</span>
        <span class="molly-now-side">{{ $for($now['startedAt']) }}@if(count($work['running']) > 1) · {{ count($work['running']) - 1 }} more @endif</span>
        @else
        <strong>Nothing is running</strong>
        @if($last)<span class="molly-now-line">Last: {{ $last['label'] }} · {{ $last['ticket']['key'] ?? '' }} {{ $last['title'] }}</span><span class="molly-now-side">{{ $ago($last['endedAt']) }}</span>@endif
        @endif
        <span class="molly-now-toggle" aria-hidden="true"></span>
    </summary>
    <div class="molly-now-panel">
        @foreach($work['running'] as $item)
        <section>
            <h2>{{ $item['title'] }}</h2>
            @if($item['ticket'])<p>For @if($item['ticket']['url'])<a href="{{ $item['ticket']['url'] }}" target="_blank" rel="noreferrer">{{ $item['ticket']['key'] }}</a>@else{{ $item['ticket']['key'] }}@endif @if($item['ticket']['title']) {{ $item['ticket']['title'] }}@endif</p>@endif
            @if($item['step'])
            <ol class="molly-now-steps">
                @php($at = array_search($item['step'], \Sifrious\Molly\Work\LoopRun::STEPS, true))
                @foreach(\Sifrious\Molly\Work\LoopRun::STEPS as $index => $step)
                <li @class(['done' => $index < $at, 'current' => $index === $at]) @if($index === $at) aria-current="step" @endif>{{ $step }}</li>
                @endforeach
            </ol>
            @endif
            <dl>
                <div><dt>Status</dt><dd>{{ $item['label'] }}</dd></div>
                <div><dt>Doing</dt><dd>{{ $item['doing'] }}</dd></div>
                @if($item['attempt'])<div><dt>Attempt</dt><dd>{{ $item['attempt'] }}</dd></div>@endif
                <div><dt>Running for</dt><dd>{{ $for($item['startedAt']) }}</dd></div>
            </dl>
            @if($item['problems'])<p>The last checks found: {{ implode(' ', $item['problems']) }}</p>@endif
            @if($item['url'])<p><a href="{{ $item['url'] }}">Open the task</a></p>@endif
        </section>
        @endforeach
        @if($last)
        <section>
            <h2>{{ $now ? 'Before this' : 'Last finished' }}</h2>
            <p>{{ $last['label'] }} {{ $ago($last['endedAt']) }}: {{ $last['ticket']['key'] ?? '' }} {{ $last['title'] }}</p>
            @if($last['problems'])<p>The last checks found: {{ implode(' ', $last['problems']) }}</p>@endif
        </section>
        @elseif(! $now)
        <p>Molly has no runs or finished tasks to show yet.</p>
        @endif
        @if($work['waiting'])<p>{{ $work['waiting'] }} saved {{ $work['waiting'] === 1 ? 'task waits' : 'tasks wait' }} to start.</p>@endif
        @if($work['error'])<p>{{ $work['error'] }}</p>@endif
        <p><a class="molly-now-more" href="{{ route('molly.status') }}">Event log and health checks</a></p>
    </div>
</details>
