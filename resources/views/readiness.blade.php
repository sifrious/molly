@extends('molly::layout')
@section('title', 'Readiness')
@section('content')
@php
    $results = ['failed' => 'Failed', 'unknown' => 'Unknown', 'passed' => 'Passed'];
    $checks = collect($report['checks'] ?? [])->groupBy(fn (array $row): string => isset($results[$row['status']]) ? $row['status'] : 'unknown');
@endphp
<div class="head">
    <p class="kicker">@if($error)Workspace not found @elseif($report['ready'])No failed checks @else{{ $checks->get('failed', collect())->count() }} failed @endif</p>
    <h1 class="display">Ready to <span class="mw-grad-word">run?</span></h1>
    <p class="lede">The checks of <code>php artisan molly:doctor</code> for one workspace, except the database write probe. Refresh reads the checks again. It does not install a model, start a task, or write a plan row.</p>
</div>
<form class="plate" method="get" action="{{ route('molly.readiness') }}">
    <div class="plate-body field-row">
        <div>
            <label for="workspace">Workspace</label>
            <input class="field" id="workspace" name="workspace" value="{{ $workspace }}" required maxlength="4096" aria-describedby="workspace-help">
        </div>
        <button class="button" type="submit">Refresh checks</button>
        <p class="hint" id="workspace-help">An existing Laravel project directory. The same path a task stores as its workspace.</p>
    </div>
</form>
@if($error)
<p class="notice errors" role="alert">{{ $error }}</p>
@elseif($report['ready'])
<p class="notice" role="status">This workspace has no failed checks. A check marked Unknown was not measured, and Unknown is not a pass.</p>
@else
<p class="notice errors" role="alert">This workspace needs action. Read the next step on each failed check.</p>
@endif
@if($report)
<div class="stats three">
    @foreach($results as $id => $label)
    @php([$count, $tag] = [$checks->get($id, collect())->count(), $checks->has($id) ? 'a' : 'div'])
    <{{ $tag }} class="stat check-{{ $id }}" @if($tag === 'a') href="#checks-{{ $id }}" @endif><span class="stat-n">{{ $count }}</span> <span class="stat-l">{{ $label }}</span></{{ $tag }}>
    @endforeach
</div>
@foreach($results as $id => $label)
@continue(! $checks->has($id))
<section aria-labelledby="checks-{{ $id }}">
    <div class="group-head"><h2 class="label" id="checks-{{ $id }}">{{ $label }}</h2><span class="muted">{{ $checks[$id]->count() }}</span></div>
    {{-- The table scrolls sideways on a narrow screen, so the wrap takes keyboard focus and has a name. --}}
    <div class="table-wrap" tabindex="0" role="region" aria-label="{{ $label }} checks"><table class="ledger checks">
        <thead><tr><th scope="col">Check</th><th scope="col">Result</th><th scope="col">{{ $id === 'passed' ? 'What Molly found' : 'Next step' }}</th><th scope="col">Code</th></tr></thead>
        <tbody>
        @foreach($checks[$id] as $row)
            <tr>
                <th scope="row">{{ $row['name'] }}</th>
                <td><span class="chip check-{{ $id }}">{{ $label }}</span></td>
                <td>{{ $row['message'] }}</td>
                <td><code>{{ $row['code'] }}</code></td>
            </tr>
        @endforeach
        </tbody>
    </table></div>
</section>
@endforeach
<p class="muted">Unknown means Molly did not measure it. Run history stays Unknown here because this page does not insert a row. <code>php artisan molly:doctor --workspace={{ $workspace }}</code> runs that probe and rolls it back.</p>
@endif
@endsection
