@extends('molly::layout')
@section('title', 'Run evidence')
@section('content')
@php
    $checks = $report['review']['checks'] ?? [];
    $findings = $report['review']['findings'] ?? [];
    $blocking = count(array_filter($findings, fn ($finding) => ($finding['severity'] ?? null) === 'blocking'));
    $pestSentence = \Sifrious\Molly\Execution\Isolation::pest($report['verification'] ?? []);
@endphp
<h1>Run evidence</h1>
<livewire:molly-run-status :run-id="$run->id" />
<div class="actions">
    <a href="{{ route('molly.runs.show', $run->id) }}">Refresh all evidence</a>
    @if($run->task_id)<a href="{{ route('molly.tasks.show', $run->task_id) }}">View task and attempts</a>@endif
</div>
@if(isset($report['summary']))<p>{{ $report['summary'] }}</p>@endif
@if(isset($report['error']))<p class="notice errors">{{ is_string($report['error']) ? $report['error'] : json_encode($report['error']) }}</p>@endif
<div class="evidence-summary">
    <p>Tarpit: {{ count($checks) }} of 7 checks recorded. {{ count($findings) }} {{ count($findings) === 1 ? 'finding' : 'findings' }} recorded, {{ $blocking }} blocking.</p>
    <p>Clever: before {{ $report['complexity_before']['status'] ?? 'not run' }}; after {{ $report['complexity_after']['status'] ?? 'not run' }}.</p>
    <p>{{ $pestSentence }} Tests: {{ $report['verification']['tests'] ?? 'Not recorded' }}. Assertions: {{ $report['verification']['assertions'] ?? 'Not recorded' }}.</p>
</div>
<nav class="report-nav" aria-label="Run evidence sections">
    <a href="#tarpit">Tarpit findings</a>
    <a href="#clever">Clever measurements</a>
    <a href="#pest">Pest verification</a>
    <a href="#pipeline">Process pipeline</a>
    <a href="#conversation">Step I/O</a>
    <a href="#ask-model-panel">Ask model</a>
    <a href="#changes">What changed</a>
</nav>

@if(!empty($pipeline ?? []))
<section id="pipeline" class="plate" aria-label="Process visualization">
    <div class="plate-head rainbow"><h2 class="label">Process pipeline</h2></div>
    <div class="plate-body">
        <div class="row" style="gap:10px;flex-wrap:wrap;align-items:stretch">
            @foreach($pipeline as $idx => $stage)
                <div style="flex:1;min-width:150px;border:1px solid #d0d7de;border-radius:8px;padding:10px">
                    <div style="font-weight:600">{{ $stage['label'] }}</div>
                    <div class="muted" style="font-size:12px;margin-top:4px">{{ $stage['detail'] }}</div>
                    <span class="chip" style="margin-top:6px;display:inline-block">{{ strtoupper($stage['status']) }}</span>
                </div>
            @endforeach
        </div>
    </div>
</section>
@endif

<section id="conversation" class="plate" aria-label="Conversation step input and output">
    <div class="plate-head"><h2 class="label">Step input &amp; output conversation</h2></div>
    <div class="plate-body stack">
        @forelse($conversation ?? [] as $turn)
            @php $isLongTurn = strlen((string) ($turn['content'] ?? '')) > 500; @endphp
            <div style="border-left:4px solid {{ $turn['role'] === 'input' ? '#0969da' : ($turn['role'] === 'error' ? '#cf222e' : '#1a7f37') }};padding:10px 14px;background:#f6f8fa;border-radius:6px">
                <div style="display:flex;justify-content:space-between;align-items:center;gap:8px">
                    <span style="font-weight:600;font-size:12px;text-transform:uppercase">{{ $turn['label'] }}</span>
                    <span class="chip">{{ strtoupper((string) ($turn['role'] ?? 'output')) }}</span>
                </div>
                @if($isLongTurn)
                    <details open style="margin-top:6px">
                        <summary style="cursor:pointer;font-size:12px">Toggle full {{ $turn['role'] === 'input' ? 'prompt' : 'output' }} ({{ strlen((string) $turn['content']) }} chars)</summary>
                        <pre style="white-space:pre-wrap;margin:6px 0 0;max-height:360px;overflow:auto">{{ $turn['content'] }}</pre>
                    </details>
                @else
                    <pre style="white-space:pre-wrap;margin:6px 0 0">{{ $turn['content'] }}</pre>
                @endif
            </div>
        @empty
            <p class="muted">No step prompt/response transcript recorded for this run yet.</p>
        @endforelse
    </div>
</section>

<section id="ask-model-panel" class="plate" aria-label="Ask a model about this run or step">
    <div class="plate-head"><h2 class="label">Ask a model about this run or step</h2></div>
    <div class="plate-body stack">
        @if(session('ask_result'))
            @php $ask = session('ask_result'); @endphp
            <div class="notice" role="status">
                <strong>{{ $ask['provider'] }} · {{ $ask['model'] }} (step: {{ $ask['step'] }})</strong>
                <div class="muted">Q: {{ $ask['question'] }}</div>
                @if(in_array($ask['status'] ?? 'ok', ['unconfigured', 'error'], true))
                    <div class="ask-status-{{ $ask['status'] }}" style="margin-top:6px;font-weight:700">{{ $ask['status'] === 'unconfigured' ? 'Not sent: the model was not called' : 'Model request failed' }}</div>
                @else
                    <div class="muted" style="margin-top:6px">Model answer</div>
                @endif
                <pre style="white-space:pre-wrap;margin-top:6px">{{ $ask['answer'] }}</pre>
            </div>
        @endif
        <form class="stack" method="post" action="{{ route('molly.runs.ask', $run->id) }}">
            @csrf
            <div class="field-row even">
                <div>
                    <label for="ask-step">Target step</label>
                    <select class="field" id="ask-step" name="step">
                        <option value="whole-run">Whole run</option>
                        <option value="task">1. Task &amp; Scope</option>
                        <option value="context">2. Graph &amp; Context</option>
                        <option value="model">3. Agentic Loop</option>
                        <option value="verify">4. Verification &amp; Review</option>
                    </select>
                </div>
                <div>
                    <label for="ask-provider">Model provider</label>
                    <select class="field" id="ask-provider" name="provider">
                        <option value="ollama">Local Ollama</option>
                        <option value="openai_compatible">Other (OpenAI-compatible endpoint)</option>
                    </select>
                </div>
                <div>
                    <label for="ask-model">Model</label>
                    <input class="field" id="ask-model" name="model" list="molly-local-models" value="{{ ($localModels ?? [])[0] ?? 'qwen3-vl:2b-instruct' }}" placeholder="Model name">
                    <datalist id="molly-local-models">
                        @foreach($localModels ?? [] as $m)<option value="{{ $m }}">@endforeach
                    </datalist>
                </div>
            </div>
            <div class="field-row even" id="ask-external-fields" style="display:none">
                <div>
                    <label for="ask-endpoint">External endpoint (OpenAI-compatible)</label>
                    <input class="field" id="ask-endpoint" name="endpoint" placeholder="http://127.0.0.1:11434/v1/chat/completions">
                </div>
                <div>
                    <label for="ask-key-env">API key env var (optional)</label>
                    <input class="field" id="ask-key-env" name="api_key_env" placeholder="OPENAI_API_KEY">
                </div>
            </div>
            <div>
                <label for="ask-question">Question about this run or step</label>
                <textarea class="field" id="ask-question" name="question" rows="2" required placeholder="e.g. Why did verification fail, or what changed in the patch?"></textarea>
            </div>
            <div><button class="button" type="submit">Ask model</button></div>
        </form>
    </div>
</section>
<script>
(function() {
  var p = document.getElementById('ask-provider');
  var ext = document.getElementById('ask-external-fields');
  if (!p || !ext) return;
  function sync() { ext.style.display = p.value === 'openai_compatible' ? '' : 'none'; }
  p.addEventListener('change', sync);
  sync();
})();
</script>

<h2 id="tarpit">Tarpit review</h2>
<p>{{ $writer['kind'] === 'unknown' ? 'The run does not say which model reviewed the supplied files.' : $writer['name'].' reviewed the supplied files.' }} A clean review does not prove whole-repository safety.</p>
<table><caption>All seven complexity checks</caption><thead><tr><th scope="col">Check</th><th scope="col">Status</th><th scope="col">Evidence</th></tr></thead><tbody>
@foreach(['A' => 'Derived state', 'B' => 'I/O and domain decisions', 'C' => 'Transport policy', 'D' => 'Hidden ordering', 'E' => 'Unused abstractions', 'F' => 'Size, nesting, duplication', 'G' => 'Caches and dependencies'] as $code => $label)
<tr><th scope="row">{{ $code }}. {{ $label }}</th><td>{{ $report['review']['checks'][$code]['status'] ?? 'Not run' }}</td><td>{{ $report['review']['checks'][$code]['evidence'] ?? 'No evidence recorded.' }}</td></tr>
@endforeach
</tbody></table>
<h3>Findings</h3>
@forelse($report['review']['findings'] ?? [] as $finding)
<article><h4>{{ $finding['path'] }}:{{ $finding['line'] }}</h4><p>{{ $finding['severity'] }} / {{ $finding['classification'] }}</p><p>{{ $finding['problem'] }}</p><p>Suggested change: {{ $finding['recommendation'] }}</p></article>
@empty<p>No findings recorded. Missing review evidence does not count as a clean review.</p>@endforelse
<h2 id="clever">Clever measurements</h2>
<p>Read each measurement separately. Lower counts alone do not prove a simpler design. Skipped checks are not passing checks. The default owned paths omit tests and resources/views.</p>
@php
    $beforeProbes = collect($report['complexity_before']['probes'] ?? [])->keyBy('key');
    $afterProbes = collect($report['complexity_after']['probes'] ?? [])->keyBy('key');
    $probeKeys = $beforeProbes->keys()->merge($afterProbes->keys())->unique();
@endphp
@foreach(['complexity_before' => 'Before changes', 'complexity_after' => 'After changes'] as $key => $label)
    @if(isset($report[$key]['reason']))<p>{{ $label }}: {{ $report[$key]['reason'] }}</p>@endif
    @if(isset($report[$key]['detail']))<p>{{ $label }} detail: {{ is_string($report[$key]['detail']) ? $report[$key]['detail'] : json_encode($report[$key]['detail']) }}</p>@endif
@endforeach
@if($probeKeys->isEmpty())<p>No Clever measurements recorded.</p>@endif
@foreach($probeKeys as $key)
    @include('molly::probe', ['before' => $beforeProbes->get($key, []), 'after' => $afterProbes->get($key, []), 'probeKey' => $key])
@endforeach
<h2 id="pest">Pest verification</h2>
<p>{{ $pestSentence }} Tests: {{ $report['verification']['tests'] ?? 'Not recorded' }}. Assertions: {{ $report['verification']['assertions'] ?? 'Not recorded' }}.</p>
<p>Pest runs only the selected test file. Review the assertions because Molly may edit that file.</p>
@if(isset($report['verification']['output']))<details><summary>Test output</summary><pre>{{ $report['verification']['output'] }}</pre></details>@endif
<h2 id="changes">Changed files</h2>
@if($report['changes_unavailable'] ?? false)<p>Changed files could not be read. Inspect the workspace before retrying.</p>@endif
@forelse($report['changes'] ?? [] as $change)
<details>
    <summary>{{ $change['path'] }} · {{ $change['status'] ?? 'Status not recorded' }}</summary>
    <dl>
        <dt>Before SHA-256</dt><dd><code>{{ $change['before_hash'] ?? 'Not recorded or file absent' }}</code></dd>
        <dt>After SHA-256</dt><dd><code>{{ $change['after_hash'] ?? 'Not recorded or file absent' }}</code></dd>
    </dl>
    <p>File contents are not stored in this report. Compare the workspace diff with these recorded hashes.</p>
</details>
@empty<p>No changed files recorded.</p>@endforelse
<h3>Component changes</h3>
@if(($report['components']['status'] ?? null) === 'compared')
    @if(empty($report['components']['changes']))<p>No recognized component source files were present in either run snapshot.</p>@else
    <div class="table-scroll"><table><caption>Selected component source changes</caption><thead><tr><th scope="col">Component ID</th><th scope="col">Kind</th><th scope="col">Status</th></tr></thead><tbody>
    @foreach($report['components']['changes'] as $component)<tr><th scope="row"><code>{{ $component['id'] }}</code></th><td>{{ $component['kind'] }}</td><td>{{ $component['status'] }}</td></tr>@endforeach
    </tbody></table></div>
    @endif
@else<p>{{ $report['components']['reason'] ?? 'Component changes were not recorded.' }}</p>@endif
<p>Component IDs describe recognized Blade and Livewire source paths. A source change does not establish a visual change.</p>
<h3>Source snapshots</h3>
@if(empty($report['snapshots']))<p>Component snapshots were not recorded for this run.</p>@else
    @foreach(['task_creation' => 'Task creation', 'before' => 'Before execution', 'after' => 'After execution'] as $key => $label)
    @php($snapshot = $report['snapshots'][$key] ?? [])
    <details><summary>{{ $label }}: {{ $snapshot['status'] ?? 'Not recorded' }}</summary>
        @if(($snapshot['status'] ?? null) === 'captured')
        <p>Captured {{ $snapshot['captured_at'] }}. A null hash means the selected file was absent at capture.</p>
        <div class="table-scroll"><table><caption>{{ $label }} source metadata</caption><thead><tr><th scope="col">File</th><th scope="col">SHA-256</th><th scope="col">Component ID</th></tr></thead><tbody>
        @foreach($snapshot['files'] as $file)<tr><th scope="row"><code>{{ $file['path'] }}</code></th><td><code>{{ $file['sha256'] ?? 'File absent' }}</code></td><td><code>{{ $file['component']['id'] ?? 'Not a recognized component path' }}</code></td></tr>@endforeach
        </tbody></table></div>
        <p>Preview: {{ $snapshot['preview']['status'] }}. {{ $snapshot['preview']['reason'] }}</p>
        @elseif($key === 'task_creation' && $snapshot === [])<p>No task-creation snapshot is available. The original task context is unknown.</p>
        @else<p>{{ $snapshot['reason'] ?? 'Snapshot evidence is unavailable.' }}</p>@endif
    </details>
    @endforeach
@endif
@if(isset($report['advice']))
<section aria-labelledby="advice-heading">
<h2 id="advice-heading">Saved next-step advice</h2>
<p>{{ $report['advice']['reason'] ?? 'Read the saved advice in the complete report.' }}</p>
<p>Requested at {{ $report['advice']['recorded_at'] ?? 'an unknown time' }}. Task commands check current state and limits again.</p>
</section>
@endif
<h2>Run details</h2>
<details><summary>Run ID and workspace</summary><dl><dt>Run ID</dt><dd>{{ $run->id }}</dd><dt>Workspace</dt><dd>{{ $run->workspace }}</dd>
@if(($report['execution_target']['kind'] ?? null) === 'orb')
@php($target = $report['execution_target'])
<dt>Execution target</dt><dd>Orb {{ $target['orb']['name'] ?? 'unknown' }} (<code>{{ $target['target_id'] ?? 'no ID' }}</code>), {{ $target['orb']['runtime'] ?? 'unknown runtime' }} / {{ $target['orb']['model'] ?? 'chosen by Amp' }}</dd>
<dt>Starting revision</dt><dd><code>{{ $target['starting_revision'] ?? 'Not recorded' }}</code></dd>
<dt>Worktree diff</dt><dd>{{ ($target['diff']['status'] ?? null) === 'captured' ? 'sha256 '.$target['diff']['sha256'].', '.$target['diff']['bytes'].' bytes' : ($target['diff']['reason'] ?? 'Not recorded') }}</dd>
<dt>Result</dt><dd>{{ $target['result'] ?? 'Not recorded' }}</dd>
@endif
</dl></details>
@if(!empty($report['branches']))
<details><summary>Execution branch details</summary>
<p>Execution mode: {{ $report['mode'] ?? 'Not recorded' }}. A branch result is separate from the run's completion decision.</p>
<div class="table-scroll"><table><caption>Recorded branch outcomes</caption><thead><tr><th scope="col">Branch</th><th scope="col">Status</th><th scope="col">Execution</th><th scope="col">Timing</th><th scope="col">Failure</th></tr></thead><tbody>
@foreach($report['branches'] as $branch)
<tr><th scope="row">{{ $branch['kind'] ?? 'Unknown' }}<br><code>{{ $branch['branch_id'] ?? 'Not recorded' }}</code></th><td>{{ $branch['status'] ?? 'Not recorded' }}</td><td>{{ $branch['execution_target'] ?? 'Not recorded' }}<br>{{ $branch['provider'] ?? '' }} {{ $branch['model'] ?? '' }}</td><td>Started {{ $branch['started_at'] ?? 'Not recorded' }}<br>Finished {{ $branch['finished_at'] ?? 'Not recorded' }}</td><td>{{ $branch['failure_classification'] ?? 'None recorded' }}</td></tr>
@endforeach
</tbody></table></div></details>
@endif
<details><summary>Full saved report as JSON</summary><pre>{{ json_encode($report, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE) }}</pre></details>

@endsection
