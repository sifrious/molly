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
    $typeCounts = [];
    foreach ($nodes as $n) {
        $t = (string) ($n['type'] ?? 'other');
        $typeCounts[$t] = ($typeCounts[$t] ?? 0) + 1;
    }
    arsort($typeCounts);
    $maxTypeCount = $typeCounts === [] ? 1 : max($typeCounts);
    $typeRows = [];
    $rowIdx = 0;
    foreach ($typeCounts as $typeKey => $cnt) {
        $bw = max(8, (int) round(($cnt / $maxTypeCount) * 320));
        $typeRows[] = [
            'label' => $types[$typeKey] ?? $typeKey,
            'count' => $cnt,
            'bw' => $bw,
            'y' => 8 + $rowIdx * 26,
        ];
        $rowIdx++;
    }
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
                    <{{ $tag }} class="card state-{{ $state($item['node']) }}{{ $item['node']['type'] === 'blocker' ? ' on-critical' : '' }}" @if($tag === 'a') href="{{ route('molly.runs.show', $item['node']['key']) }}" @endif title="{{ $item['node']['label'] }}" style="left: {{ $item['x'] }}px; top: {{ $item['y'] + 32 }}px; width: {{ \Sifrious\Molly\Knowledge\ProjectBoard::CARD_WIDTH }}px; min-height: {{ \Sifrious\Molly\Knowledge\ProjectBoard::CARD_HEIGHT }}px"><b>{{ $title }}</b><span>{{ $detail }}</span></{{ $tag }}>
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
<section class="plate" aria-label="Graph retrieval and code search">
    <div class="plate-head"><h2 class="label">Graph retrieval &amp; code representation explorer</h2><a href="{{ route('molly.loop.index') }}">Customize agentic loop &rarr;</a></div>
    <div class="plate-body">
        <form class="field-row filters" method="get" action="{{ route('molly.graph') }}" style="margin-bottom:12px">
            <input type="hidden" name="workspace" value="{{ $workspace }}">
            <div><label for="graph-q">Search nodes / code files / symbols</label><input id="graph-q" type="text" name="q" value="{{ $query ?? '' }}" placeholder="e.g. RunController, file, blocker"></div>
            <div>
                <label for="graph-type">Node type</label>
                <select id="graph-type" name="type">
                    <option value="">All types</option>
                    @foreach(array_keys($typeCounts) as $tk)
                        <option value="{{ $tk }}" {{ ($typeFilter ?? '') === $tk ? 'selected' : '' }}>{{ $types[$tk] ?? $tk }} ({{ $typeCounts[$tk] }})</option>
                    @endforeach
                </select>
            </div>
            <button type="submit">Filter graph</button>
            @if(($query ?? '') !== '' || ($typeFilter ?? '') !== '')
                <a href="{{ route('molly.graph', ['workspace' => $workspace]) }}">Clear</a>
            @endif
        </form>
        @php($shownNodes = $matchedNodes ?? $nodes)
        @if(session('index_result'))
            @php($indexResult = session('index_result'))
            <p class="notice graph-index-result" role="status" style="border-left:4px solid {{ !empty($indexResult['ok']) ? '#2da44e' : '#cf222e' }};padding-left:10px">
                <strong>{{ !empty($indexResult['ok']) ? 'Indexed' : 'Not indexed' }}:</strong> {{ $indexResult['message'] ?? '' }}
            </p>
        @endif
        <details class="graph-index-controls" open style="border:1px solid var(--border,#d0d7de);border-radius:8px;padding:10px;margin-bottom:12px">
            <summary style="cursor:pointer;font-weight:600">Populate Three-Graph Knowledge Store</summary>
            <form method="post" action="{{ route('molly.graph.index') }}" style="margin-top:8px">
                @csrf
                <div class="field-row even">
                    <div><label for="index-workspace">Workspace directory</label><input id="index-workspace" class="field" type="text" name="workspace" value="{{ $workspace }}" required maxlength="4096"></div>
                    <div><label for="index-workspace-id">Workspace ID</label><input id="index-workspace-id" class="field" type="text" name="workspace_id" value="molly" maxlength="200"></div>
                    <div><label for="index-package-name">Composer package (optional, auto from composer.lock)</label><input id="index-package-name" class="field" type="text" name="package_name" placeholder="e.g. laravel/framework" maxlength="200"></div>
                    <div><label for="index-docs-dir">Framework docs directory (optional, defaults to workspace docs/)</label><input id="index-docs-dir" class="field" type="text" name="docs_dir" placeholder="{{ rtrim($workspace, '/') }}/docs" maxlength="4096"></div>
                </div>
                <div class="row">
                    <button class="button" type="submit" name="kind" value="application">Index Application Code</button>
                    <button class="button" type="submit" name="kind" value="framework-docs">Index Framework Docs</button>
                    <button class="button" type="submit" name="kind" value="work">Index Work / Runs Graph</button>
                </div>
            </form>
            <p class="muted" style="font-size:12px;margin-top:6px">Each button writes that graph into the shared SQLite knowledge store shown in the coverage cards below, using the same indexing as the Rust dashboard.</p>
        </details>
        @if(!empty($threeGraphCoverage ?? []))
            <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:10px;margin-bottom:12px">
                @foreach(['framework' => 'Framework Docs Graph', 'application' => 'Application Code Graph', 'work' => 'Work / Project Graph'] as $k => $title)
                    <div style="border:1px solid var(--border,#d0d7de);border-radius:8px;padding:10px">
                        <div style="font-size:11px;text-transform:uppercase;opacity:0.75">{{ $title }}</div>
                        <div style="font-size:20px;font-weight:700">{{ $threeGraphCoverage[$k]['nodes'] ?? 0 }} nodes</div>
                        <div class="muted" style="font-size:12px">{{ $threeGraphCoverage[$k]['edges'] ?? 0 }} edges</div>
                    </div>
                @endforeach
            </div>
        @endif
        <p class="muted">Showing {{ count($shownNodes) }} of {{ count($nodes) }} indexed nodes · {{ count($edges) }} relationships. Click any node below to inspect its source code and relationships.</p>
        @if(!empty($selectedNode))
            <div style="border:1px solid var(--border,#d0d7de);border-radius:8px;padding:12px;margin:12px 0;background:#f6f8fa">
                <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap">
                    <div>
                        <span class="chip">{{ strtoupper((string) ($selectedNode['type'] ?? 'node')) }}</span>
                        <strong style="margin-left:6px">{{ $selectedNode['label'] ?? $selectedNode['id'] }}</strong>
                    </div>
                    <small class="muted">ID: <code>{{ $selectedNode['id'] ?? '' }}</code></small>
                </div>
                <div style="display:grid;grid-template-columns:1fr 1fr;gap:12px;margin-top:8px;font-size:12px">
                    <div>
                        <strong>Outgoing ({{ count($selectedOutgoing ?? []) }})</strong>
                        @forelse($selectedOutgoing ?? [] as $oe)
                            <div>&rarr; <code>{{ $oe['relation'] }}</code> <a href="{{ route('molly.graph', ['workspace' => $workspace, 'node' => $oe['to'], 'q' => $query ?? '', 'type' => $typeFilter ?? '']) }}">{{ $labels[$oe['to']] ?? $oe['to'] }}</a></div>
                        @empty
                            <div class="muted">None</div>
                        @endforelse
                    </div>
                    <div>
                        <strong>Incoming ({{ count($selectedIncoming ?? []) }})</strong>
                        @forelse($selectedIncoming ?? [] as $ie)
                            <div>&larr; <a href="{{ route('molly.graph', ['workspace' => $workspace, 'node' => $ie['from'], 'q' => $query ?? '', 'type' => $typeFilter ?? '']) }}">{{ $labels[$ie['from']] ?? $ie['from'] }}</a> <code>{{ $ie['relation'] }}</code></div>
                        @empty
                            <div class="muted">None</div>
                        @endforelse
                    </div>
                </div>
                @if(!empty($selectedSource))
                    <div style="margin-top:10px">
                        <strong style="font-size:12px">Source Code (<code>{{ $selectedSource['path'] }}</code>)</strong>
                        <span class="chip" style="margin-left:6px;font-size:11px">{{ ($selectedSource['source_kind'] ?? 'live_preview') === 'frozen_indexed_node' ? 'Frozen indexed source' : 'Live workspace preview (not citation evidence)' }}</span>
                        <pre style="white-space:pre;overflow:auto;max-height:260px;margin:6px 0 0;padding:10px;background:#fff;border:1px solid #d0d7de;border-radius:6px;font-size:12px">{{ $selectedSource['lines'] }}</pre>
                    </div>
                @endif
            </div>
        @endif
        @if(($query ?? '') !== '' || ($typeFilter ?? '') !== '')
            <div class="table-wrap" style="margin-bottom:12px"><table class="ledger">
                <thead><tr><th>Type</th><th>Label / Path</th><th>ID</th></tr></thead>
                <tbody>
                @forelse($shownNodes as $mn)
                    <tr><td>{{ $types[$mn['type'] ?? ''] ?? ($mn['type'] ?? 'other') }}</td><td><code>{{ $mn['label'] ?? '' }}</code></td><td><small>{{ $mn['id'] ?? '' }}</small></td></tr>
                @empty
                    <tr><td colspan="3" class="muted">No nodes match that filter.</td></tr>
                @endforelse
                </tbody>
            </table></div>
        @endif
    </div>
</section>

<section class="plate" aria-label="Graph and code representation summary">
    <div class="plate-head"><h2 class="label">Graph &amp; code representation breakdown</h2><a href="{{ route('molly.loop.index') }}">Customize agentic loop &rarr;</a></div>
    <div class="plate-body">
        @if($typeRows === [])
            <p class="muted">No indexed nodes yet. Run a task or index a workspace to populate code, verification, and task nodes.</p>
        @else
            <svg viewBox="0 0 560 {{ count($typeRows) * 26 + 12 }}" width="100%" style="max-width:560px;height:auto" role="img" aria-label="Node counts by type">
                @foreach($typeRows as $row)
                    <text x="0" y="{{ $row['y'] + 13 }}" font-size="12" fill="currentColor">{{ $row['label'] }}</text>
                    <rect x="160" y="{{ $row['y'] + 2 }}" width="{{ $row['bw'] }}" height="14" rx="4" fill="#0969da" opacity="0.85"></rect>
                    <text x="{{ 168 + $row['bw'] }}" y="{{ $row['y'] + 13 }}" font-size="12" fill="currentColor">{{ $row['count'] }}</text>
                @endforeach
            </svg>
        @endif
    </div>
</section>

<details {{ $edges === [] ? 'open' : '' }}>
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
                <tr><th scope="row">{{ $node['type'] }}</th><td><a href="{{ route('molly.graph', ['workspace' => $workspace, 'node' => $node['id'], 'q' => $query ?? '', 'type' => $typeFilter ?? '']) }}">{{ $node['label'] }}</a></td></tr>
            @endforeach
            </tbody>
        </table></div>
    </div>
</details>
@endsection
