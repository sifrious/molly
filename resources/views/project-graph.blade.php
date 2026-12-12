@extends('molly::layout')
@section('title', 'Project graph')
@section('content')
@php
    $board = \Sifrious\Molly\Knowledge\ProjectBoard::draw($nodes, $edges);
    $labels = array_column($nodes, 'label', 'id');
    $state = fn (array $node): string => match (true) {
        $node['type'] === 'blocker', in_array($node['metadata']['status'] ?? null, ['failed', 'stopped'], true), ($node['metadata']['state'] ?? null) === 'FAIL' => 'blocked',
        ($node['metadata']['status'] ?? null) === 'running' => 'in_progress',
        ($node['metadata']['status'] ?? null) === 'completed', ($node['metadata']['state'] ?? null) === 'PASS', in_array($node['type'], ['pull_request', 'commit'], true) => 'ready',
        $node['type'] === 'verifier_evidence' => 'unchecked',
        default => 'waiting',
    };
    $types = ['github_issue' => 'GitHub issue', 'acceptance_test' => 'Required test', 'file' => 'File', 'approval' => 'Approval', 'pull_request' => 'Pull request', 'commit' => 'Commit'];
    $card = fn (array $item): array => match ($item['node']['type']) {
        'run' => ['Attempt '.($item['row'] + 1), ucfirst((string) ($item['node']['metadata']['status'] ?? 'Not recorded'))],
        'verifier_evidence' => [$item['node']['label'], $item['node']['metadata']['state'] ?? 'Not recorded'],
        'blocker' => ['Blocked by '.($item['node']['metadata']['verifier'] ?? 'a check'), $item['node']['label']],
        default => [$types[$item['node']['type']] ?? $item['node']['type'], $item['node']['label']],
    };
@endphp
<div class="head">
    <p class="kicker">{{ count($board['lanes']) }} {{ count($board['lanes']) === 1 ? 'task' : 'tasks' }} · {{ count($nodes) }} records · {{ count($blockers) }} {{ count($blockers) === 1 ? 'blocker' : 'blockers' }}</p>
    <h1 class="display">How the work <span class="mw-grad-word">connects.</span></h1>
    <p class="lede">Each lane is a saved task. From left to right: what it may change, its attempts, their checks, and what blocked it or came out. This page rebuilds the graph from saved records. It does not start an agent or open a pull request.</p>
</div>
<form class="plate" method="get" action="{{ route('molly.graph') }}">
    <div class="plate-body field-row">
        <div>
            <label for="workspace">Workspace</label>
            <input class="field" id="workspace" name="workspace" value="{{ $workspace }}" required maxlength="4096" aria-describedby="workspace-help">
        </div>
        <button class="button" type="submit">Rebuild graph</button>
        <p class="hint" id="workspace-help">Molly indexes the saved tasks of this directory.@if($database) The graph file is <code>{{ $database }}</code>.@endif</p>
    </div>
</form>
@if($truncated)
<p class="notice" role="status">The view reached its 40-node limit. Blockers and tasks come first, so checks and files may be missing. Inspect one task with <code>php artisan molly:project:query</code>.</p>
@endif
<section class="plate">
    <div class="plate-head rainbow">
        <h2 class="label">Task lanes</h2>
        <div class="legend">
            <span><svg width="34" height="8" aria-hidden="true"><line class="line-blocked" x1="0" y1="4" x2="34" y2="4"/></svg>blocked by</span>
            <span><svg width="34" height="8" aria-hidden="true"><line class="line-leads" x1="0" y1="4" x2="34" y2="4"/></svg>leads to</span>
            <span><svg width="34" height="8" aria-hidden="true"><line class="line-changes" x1="0" y1="4" x2="34" y2="4"/></svg>changes a file</span>
        </div>
    </div>
    <div class="plate-body">
    @if($board['lanes'] === [])
        <div class="stack">
            <p>This workspace has no saved tasks, so there is nothing to draw yet. Each task you save gets a lane here.</p>
            <p><a class="button" href="{{ route('molly.tasks.create') }}">Create task</a></p>
            <p class="muted">The loop's own runs are not saved tasks. They are on <a href="{{ route('molly.status') }}">Status</a>.</p>
        </div>
    @else
        <div class="board board-tasks">
            <div class="lane-heads" style="width: 200px; height: {{ $board['height'] + 32 }}px">
                @foreach($board['lanes'] as $lane)
                <div class="lane-head" style="top: {{ $lane['top'] + 32 }}px; height: {{ $lane['height'] }}px">
                    <a class="lane-name" href="{{ route('molly.tasks.show', $lane['task']['key']) }}">{{ $lane['task']['label'] }}</a>
                    <span class="row"><span class="chip task-{{ $lane['task']['metadata']['status'] ?? 'pending' }}">{{ ucfirst($lane['task']['metadata']['status'] ?? 'Not recorded') }}</span></span>
                    <span class="muted">{{ $lane['attempts'] }} {{ $lane['attempts'] === 1 ? 'attempt' : 'attempts' }}</span>
                </div>
                @endforeach
            </div>
            <div class="board-scroll" tabindex="0" role="region" aria-label="Task lanes">
                <div class="lanes" style="width: {{ $board['width'] }}px; height: {{ $board['height'] + 32 }}px">
                    @foreach($board['columns'] as $column)<span class="column-name" style="left: {{ $column['x'] }}px">{{ $column['name'] }}</span>@endforeach
                    @foreach($board['lanes'] as $lane)<div class="lane" style="top: {{ $lane['top'] + 32 }}px; height: {{ $lane['height'] }}px"></div>@endforeach
                    <svg class="edges" style="top: 32px" width="{{ $board['width'] }}" height="{{ $board['height'] }}" aria-hidden="true">
                        <defs>@foreach(['blocked', 'leads', 'changes'] as $kind)<marker id="arrow-{{ $kind }}" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="9" markerHeight="9" markerUnits="userSpaceOnUse" orient="auto"><path class="arrow-{{ $kind }}" d="M0 0 L8 4 L0 8 Z"/></marker>@endforeach</defs>
                        @foreach($board['edges'] as $edge)<path class="line-{{ $edge['kind'] }}" d="{{ $edge['d'] }}" marker-end="url(#arrow-{{ $edge['kind'] }})"/>@endforeach
                    </svg>
                    @foreach($board['cards'] as $item)
                    @php([$title, $detail] = $card($item))
                    @php($tag = $item['node']['type'] === 'run' ? 'a' : 'div')
                    <{{ $tag }} class="card state-{{ $state($item['node']) }}{{ $item['node']['type'] === 'blocker' ? ' on-critical' : '' }}" @if($tag === 'a') href="{{ route('molly.runs.show', $item['node']['key']) }}" @endif title="{{ $item['node']['label'] }}" style="left: {{ $item['x'] }}px; top: {{ $item['y'] + 32 }}px; width: 180px; height: 56px"><b>{{ $title }}</b><span>{{ $detail }}</span></{{ $tag }}>
                    @endforeach
                </div>
            </div>
        </div>
    @endif
    </div>
</section>
<section>
    <div class="group-head"><h2 class="label">Verification blockers</h2><span class="muted">{{ count($blockers) }}</span></div>
    @if($blockers === [])
    <p class="muted">No required verifier failures are indexed for this workspace.</p>
    @else
    <div class="table-wrap"><table class="ledger">
        <thead><tr><th scope="col">Blocker</th><th scope="col">Verifier</th><th scope="col">State</th></tr></thead>
        <tbody>
        @foreach($blockers as $blocker)
            <tr><th scope="row">{{ $blocker['label'] }}</th><td>{{ $blocker['metadata']['verifier'] ?? 'Not recorded' }}</td><td>{{ $blocker['metadata']['state'] ?? 'Not recorded' }}</td></tr>
        @endforeach
        </tbody>
    </table></div>
    @endif
</section>
<details>
    <summary>Every record and relationship</summary>
    <div class="columns">
        <div class="table-wrap"><table class="ledger">
            <caption>Relationships</caption>
            <thead><tr><th scope="col">Relationship</th><th scope="col">From</th><th scope="col">To</th></tr></thead>
            <tbody>
            @forelse($edges as $edge)
                <tr><th scope="row">{{ $edge['relation'] }}</th><td>{{ $labels[$edge['from']] ?? $edge['from'] }}</td><td>{{ $labels[$edge['to']] ?? $edge['to'] }}</td></tr>
            @empty
                <tr><td colspan="3">This snapshot has no relationships yet.</td></tr>
            @endforelse
            </tbody>
        </table></div>
        <div class="table-wrap"><table class="ledger">
            <caption>Records, blockers first</caption>
            <thead><tr><th scope="col">Type</th><th scope="col">Name</th></tr></thead>
            <tbody>
            @foreach($nodes as $node)
                <tr><th scope="row">{{ $node['type'] }}</th><td>{{ $node['label'] }}</td></tr>
            @endforeach
            </tbody>
        </table></div>
    </div>
</details>
@endsection
