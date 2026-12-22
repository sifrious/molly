@extends('molly::layout')
@section('title', 'Loop Studio')
@section('content')
<div class="head">
    <p class="kicker">Agentic loop customization · shared with <code>molly-run</code> &amp; <code>molly-core</code></p>
    <h1 class="display">Customize every <span class="mw-grad-word">step.</span></h1>
    <p class="lede">Add, edit, reorder, enable/disable, and scope custom instructions per <strong>Install</strong>, <strong>Project</strong>, or <strong>Subset</strong> (file path glob or task prefix). Saved to <code>{{ $stepsPath }}</code> in the exact JSON array schema read by <code>molly-run</code> and <code>molly-core serve</code>.</p>
</div>

@if(session('status'))
    <div class="plate" style="border-color:#2da44e;margin-bottom:16px"><div class="plate-body">{{ session('status') }}</div></div>
@endif

<section class="plate" aria-label="Add custom loop step">
    <div class="plate-head"><h2 class="label">Add custom step</h2><span class="muted">{{ count($steps) }} configured</span></div>
    <form class="plate-body" method="post" action="{{ route('molly.loop.store') }}" style="display:grid;gap:12px">
        @csrf
        <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:12px">
            <label>Name<br><input type="text" name="name" required placeholder="e.g. Enforce Mary Perry commit author" style="width:100%"></label>
            <label>Scope<br>
                <select name="scope_kind" style="width:100%">
                    <option value="install">Install (all runs)</option>
                    <option value="project">Project (repo name or path)</option>
                    <option value="subset">Subset (path glob or task prefix)</option>
                </select>
            </label>
            <label>Scope value<br><input type="text" name="scope_value" placeholder="molly or crates/molly-core/** or MME-9834" style="width:100%"></label>
            <label>Hook stage<br>
                <select name="hook" style="width:100%">
                    <option value="before_implement">Before Implement</option>
                    <option value="during_implement">During Implement</option>
                    <option value="after_verify">After Verify</option>
                    <option value="before_repair">Before Repair</option>
                    <option value="custom_stage">Custom Stage</option>
                </select>
            </label>
            <label>Order<br><input type="number" name="order" value="{{ (count($steps) + 1) * 10 }}" min="0" max="100000" style="width:100%"></label>
            <label>Model override (optional)<br><input type="text" name="model" placeholder="e.g. qwen3:32b" style="width:100%"></label>
        </div>
        <label>Instructions injected into the agentic loop<br>
            <textarea name="instructions" rows="3" required placeholder="Specific rules, conventions, or verification checklist for this scope..." style="width:100%"></textarea>
        </label>
        <div><button type="submit">Add step</button></div>
    </form>
</section>

<section class="plate" aria-label="Configured custom steps" style="margin-top:16px">
    <div class="plate-head"><h2 class="label">Configured steps</h2><span class="muted">Ordered by execution priority</span></div>
    <div class="plate-body">
        @if($steps === [])
            <p class="muted">No custom steps configured yet. Add one above to customize the agentic loop.</p>
        @else
            <div style="display:grid;gap:12px">
                @foreach($steps as $i => $step)
                    <div style="border:1px solid var(--border,#d0d7de);border-radius:8px;padding:12px;opacity:{{ ($step['enabled'] ?? true) ? '1' : '0.6' }}">
                        <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap">
                            <div>
                                <strong>#{{ $step['order'] ?? 0 }} · {{ $step['name'] }}</strong>
                                <span class="badge">{{ strtoupper((string) ($step['scope_kind'] ?? 'install')) }}@if(!empty($step['scope_value'])): {{ $step['scope_value'] }}@endif</span>
                                <span class="badge">{{ $step['hook'] ?? 'before_implement' }}</span>
                                @if(!empty($step['model']))<span class="badge">model: {{ $step['model'] }}</span>@endif
                                @if(!($step['enabled'] ?? true))<span class="badge">DISABLED</span>@endif
                            </div>
                            <div style="display:flex;gap:6px;flex-wrap:wrap">
                                <form method="post" action="{{ route('molly.loop.toggle', $step['id']) }}">@csrf<button type="submit">{{ ($step['enabled'] ?? true) ? 'Disable' : 'Enable' }}</button></form>
                                <form method="post" action="{{ route('molly.loop.move', $step['id']) }}">@csrf<input type="hidden" name="direction" value="up"><button type="submit" @disabled($i === 0)>↑</button></form>
                                <form method="post" action="{{ route('molly.loop.move', $step['id']) }}">@csrf<input type="hidden" name="direction" value="down"><button type="submit" @disabled($i === count($steps) - 1)>↓</button></form>
                                <form method="post" action="{{ route('molly.loop.destroy', $step['id']) }}">@csrf<button type="submit">Delete</button></form>
                            </div>
                        </div>
                        <pre style="white-space:pre-wrap;margin:8px 0 0;font-family:inherit">{{ $step['instructions'] ?? '' }}</pre>
                        <details style="margin-top:10px">
                            <summary style="cursor:pointer;font-weight:600;font-size:13px">Edit step</summary>
                            <form method="post" action="{{ route('molly.loop.update', $step['id']) }}" style="display:grid;gap:8px;margin-top:8px;padding-top:8px;border-top:1px solid var(--border,#d0d7de)">
                                @csrf
                                <input type="hidden" name="enabled" value="{{ ($step['enabled'] ?? true) ? '1' : '0' }}">
                                <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(160px,1fr));gap:8px">
                                    <label>Name<br><input type="text" name="name" required value="{{ $step['name'] ?? '' }}" style="width:100%"></label>
                                    <label>Scope<br>
                                        <select name="scope_kind" style="width:100%">
                                            <option value="install" @selected(($step['scope_kind'] ?? 'install') === 'install')>Install (all runs)</option>
                                            <option value="project" @selected(($step['scope_kind'] ?? '') === 'project')>Project (repo)</option>
                                            <option value="subset" @selected(($step['scope_kind'] ?? '') === 'subset')>Subset (glob / task)</option>
                                        </select>
                                    </label>
                                    <label>Scope value<br><input type="text" name="scope_value" value="{{ $step['scope_value'] ?? '' }}" style="width:100%"></label>
                                    <label>Hook stage<br>
                                        <select name="hook" style="width:100%">
                                            <option value="before_implement" @selected(($step['hook'] ?? '') === 'before_implement')>Before Implement</option>
                                            <option value="during_implement" @selected(($step['hook'] ?? '') === 'during_implement')>During Implement</option>
                                            <option value="after_verify" @selected(($step['hook'] ?? '') === 'after_verify')>After Verify</option>
                                            <option value="before_repair" @selected(($step['hook'] ?? '') === 'before_repair')>Before Repair</option>
                                            <option value="custom_stage" @selected(($step['hook'] ?? '') === 'custom_stage')>Custom Stage</option>
                                        </select>
                                    </label>
                                    <label>Order<br><input type="number" name="order" value="{{ $step['order'] ?? 0 }}" min="0" style="width:100%"></label>
                                    <label>Model override<br><input type="text" name="model" value="{{ $step['model'] ?? '' }}" style="width:100%"></label>
                                </div>
                                <label>Instructions<br><textarea name="instructions" rows="3" required style="width:100%">{{ $step['instructions'] ?? '' }}</textarea></label>
                                <div><button type="submit">Save changes</button></div>
                            </form>
                        </details>
                    </div>
                @endforeach
            </div>
        @endif
    </div>
</section>

<section class="plate" aria-label="Effective prompt preview" style="margin-top:16px">
    <div class="plate-head"><h2 class="label">Effective resolution preview</h2><span class="muted">{{ count($resolved) }} active for target</span></div>
    <div class="plate-body">
        <form method="get" action="{{ route('molly.loop.index') }}" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:10px;margin-bottom:12px">
            <label>Project / repo<br><input type="text" name="preview_repo" value="{{ $previewRepo }}" style="width:100%"></label>
            <label>Task ID<br><input type="text" name="preview_task" value="{{ $previewTask }}" placeholder="MME-9834" style="width:100%"></label>
            <label>Target files (comma-separated)<br><input type="text" name="preview_files" value="{{ $previewFiles }}" placeholder="crates/molly-core/src/dashboard.rs" style="width:100%"></label>
            <label>Attempt stage<br>
                <select name="preview_stage" style="width:100%">
                    <option value="all" @selected($previewStage === 'all')>All</option>
                    <option value="implement" @selected($previewStage === 'implement')>Initial implement</option>
                    <option value="repair" @selected($previewStage === 'repair')>Repair attempt</option>
                </select>
            </label>
            <div style="align-self:end"><button type="submit">Preview effective steps</button></div>
        </form>
        @if($resolved === [])
            <p class="muted">No enabled steps match this target.</p>
        @else
            <ol>
                @foreach($resolved as $r)
                    <li><strong>[{{ $r['scope_kind'] }} / {{ $r['hook'] }}] {{ $r['name'] }}</strong>: {{ $r['instructions'] }}</li>
                @endforeach
            </ol>
        @endif
    </div>
</section>
@endsection
