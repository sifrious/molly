@php
    $work = app(\Sifrious\Molly\Actions\ReadWork::class)->handle(ended: 1);
    $running = $work['running'];
    $now = count($running) === 1 ? $running[0] : null;
    $last = $work['ended'][0] ?? null;
    $needs = app(\Sifrious\Molly\Actions\ReadNeedsYou::class)->count();
    $steps = \Sifrious\Molly\Work\LoopRun::STEPS;
    $name = fn (array $item): string => $item['ticket']['key'] ?? ($item['source'] === 'task' ? 'a task' : 'a run');
    $ago = fn (?int $ms): string => $ms === null ? '' : \Illuminate\Support\Carbon::createFromTimestampMs($ms)->diffForHumans();
    $for = fn (?int $ms, int $parts = 2): string => $ms === null ? '' : \Illuminate\Support\Carbon::createFromTimestampMs($ms)->diffForHumans(syntax: \Carbon\CarbonInterface::DIFF_ABSOLUTE, parts: $parts);
@endphp
<details class="molly-now" data-state="{{ $running === [] ? 'idle' : 'running' }}">
    <summary>
        <span class="molly-now-dot" aria-hidden="true"></span>
        @if($now)
        <strong>Working on {{ $name($now) }}</strong>
        <span class="molly-now-line">{{ $now['doing'] }} · {{ $now['title'] }}</span>
        <span class="molly-now-side">{{ $for($now['startedAt']) }}</span>
        @elseif($running)
        <strong>Working on {{ count($running) }}</strong>
        <span class="molly-now-chips">
            @foreach($running as $item)
            <span class="molly-now-chip">
                <b>{{ $item['ticket']['key'] ?? \Illuminate\Support\Str::limit($item['title'], 24) }}</b>
                @if($item['step'])
                @php($at = array_search($item['step'], $steps, true))
                <span class="molly-now-ticks" aria-hidden="true">@foreach($steps as $index => $step)<i @class(['done' => $index < $at, 'current' => $index === $at])></i>@endforeach</span>
                @endif
                <span>{{ $item['step'] ?? $item['doing'] }}</span>
                <span class="molly-now-who">{{ $item['writer']['name'] }}@if($item['writer']['orb']) on {{ $item['writer']['orb'] }}@endif</span>
            </span>
            @endforeach
        </span>
        @else
        <strong>Nothing is running</strong>
        @if($last)<span class="molly-now-line">Last: {{ $last['label'] }} · {{ $last['ticket']['key'] ?? '' }} {{ $last['title'] }}</span><span class="molly-now-side">{{ $ago($last['endedAt']) }}</span>@endif
        @endif
        @if($needs)<span class="molly-now-needs">{{ $needs }} {{ $needs === 1 ? 'needs' : 'need' }} you</span>@endif
        <span class="molly-now-toggle" aria-hidden="true"></span>
    </summary>
    <div class="molly-now-panel">
        @if($running)
        <ul class="molly-now-lanes">
            @foreach($running as $item)
            <li>
                <div class="molly-now-work">
                    <span class="molly-now-key">@if($item['ticket']['url'] ?? null)<a href="{{ $item['ticket']['url'] }}" target="_blank" rel="noreferrer">{{ $item['ticket']['key'] }}</a>@else{{ $item['ticket']['key'] ?? ($item['source'] === 'task' ? 'Saved task' : 'Loop run') }}@endif</span>
                    @if($item['url'])<a href="{{ $item['url'] }}">{{ $item['title'] }}</a>@else<span>{{ $item['title'] }}</span>@endif
                </div>
                <div>
                    @if($item['step'])
                    <ol class="molly-now-steps">
                        @php($at = array_search($item['step'], $steps, true))
                        @foreach($steps as $index => $step)
                        <li @class(['done' => $index < $at, 'current' => $index === $at]) @if($index === $at) aria-current="step" @endif>{{ $step }}</li>
                        @endforeach
                    </ol>
                    @endif
                    <p>{{ $item['doing'] }}@if($item['attempt']), attempt {{ $item['attempt'] }}@endif</p>
                    @if($item['problems'])<p class="molly-now-problem">The last checks found: {{ implode(' ', $item['problems']) }}</p>@endif
                </div>
                <dl>
                    <div><dt>{{ $item['writer']['label'] }}</dt><dd title="{{ $item['writer']['detail'] }}">{{ $item['writer']['name'] }}</dd></div>
                    @if($item['writer']['orb'])<div><dt>Orb</dt><dd>{{ $item['writer']['orb'] }}</dd></div>@endif
                    <div><dt>Running for</dt><dd>{{ $for($item['startedAt']) }}</dd></div>
                </dl>
            </li>
            @endforeach
        </ul>
        @endif
        @if($last)
        <section>
            <h2>{{ $running ? 'Finished last' : 'Last finished' }}</h2>
            <p>{{ $last['label'] }} {{ $ago($last['endedAt']) }}: {{ $last['ticket']['key'] ?? '' }} {{ $last['title'] }}, written by {{ $last['writer']['name'] }}</p>
            @if($last['problems'])<p class="molly-now-problem">The last checks found: {{ implode(' ', $last['problems']) }}</p>@endif
        </section>
        @elseif(! $running)
        <p>Molly has no runs or finished tasks to show yet.</p>
        @endif
        @if($work['waiting'])<p>{{ $work['waiting'] }} saved {{ $work['waiting'] === 1 ? 'task waits' : 'tasks wait' }} to start.</p>@endif
        @if($work['error'])<p>{{ $work['error'] }}</p>@endif
        <p>@if($needs)<a class="molly-now-more" href="{{ route('molly.needs-you') }}">Open the {{ $needs }} that {{ $needs === 1 ? 'needs' : 'need' }} you</a> @endif<a class="molly-now-more" href="{{ route('molly.status') }}">Event log and health checks</a></p>
    </div>
</details>
