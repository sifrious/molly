@extends('molly::layout')
@section('title', 'Tasks')
@section('content')
@php
    $states = ['pending' => 'Pending', 'running' => 'Running', 'completed' => 'Completed', 'failed' => 'Failed', 'stopped' => 'Stopped'];
    $total = array_sum($counts);
@endphp
<div class="epic-head">
    <div class="head">
        <p class="kicker">{{ $total }} saved {{ $total === 1 ? 'task' : 'tasks' }}</p>
        <h1 class="display">What you asked <span class="mw-grad-word">for.</span></h1>
        <p class="lede">A task is one small change with a required Pest test. Save a prompt and the files Molly may change, then start a run. The latest 100 tasks are listed.</p>
    </div>
    <a class="button" href="{{ route('molly.tasks.create') }}">Create task</a>
</div>
@if($total === 0)
<section class="plate">
    <div class="plate-head rainbow"><h2 class="label">No tasks yet</h2></div>
    <div class="plate-body stack">
        <p>Create a task to get started. It is saved in this application and does not run until you start it.</p>
        <p>The loop's own runs are not saved tasks. They are on <a href="{{ route('molly.status') }}">Status</a>.@if(is_file(\Sifrious\Molly\Tickets\LinearSnapshot::projectPath())) The work planned in Linear is on <a href="{{ route('molly.tickets.upcoming') }}">Upcoming</a>.@endif</p>
    </div>
</section>
@else
<nav class="stats" aria-label="Show tasks by status">
    @foreach($states as $id => $label)
    <a class="stat task-{{ $id }}" href="{{ route('molly.tasks.index', $status?->value === $id ? [] : ['status' => $id]) }}" @if($status?->value === $id) aria-current="true" @elseif($status) data-dim @endif>
        <span class="stat-n">{{ $counts[$id] ?? 0 }}</span> <span class="stat-l">{{ $label }}</span>
    </a>
    @endforeach
</nav>
<section>
    <div class="group-head">
        <h2 class="label">{{ $status ? $states[$status->value] : 'All tasks' }}</h2><span class="muted">{{ $tasks->count() }}</span>
        @if($status)<a href="{{ route('molly.tasks.index') }}">Show all</a>@endif
    </div>
    <div class="table-wrap"><table class="ledger">
        <thead><tr><th scope="col">Task</th><th scope="col">Status</th><th scope="col">Written by</th><th scope="col">Attempts</th><th scope="col">Created</th></tr></thead>
        <tbody>
        @forelse($tasks as $task)
            <tr>
                <td class="title-cell">
                    <a class="key" href="{{ route('molly.tasks.show', $task->id) }}">{{ $task->nickname ?? \Illuminate\Support\Str::limit($task->redactedPrompt(), 100) }}</a>
                    @if($task->nickname)<span class="block soft">{{ \Illuminate\Support\Str::limit($task->redactedPrompt(), 100) }}</span>@endif
                    <small class="block muted">{{ $task->id }}</small>
                </td>
                <td><span class="chip task-{{ $task->status }}">{{ $states[$task->status] ?? $task->status }}</span></td>
                <td>@include('molly::writer', ['writer' => $writers[$task->id]])</td>
                <td>{{ $task->runs->count() ?: '—' }}</td>
                <td class="nowrap" title="{{ $task->created_at }}">{{ $task->created_at?->diffForHumans() }}</td>
            </tr>
        @empty
            <tr><td colspan="5" class="muted">No task has this status.</td></tr>
        @endforelse
        </tbody>
    </table></div>
</section>
@endif
@endsection
