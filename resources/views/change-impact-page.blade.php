@extends('molly::layout')
@section('title', 'Change impact')
@section('content')
<h1>Change impact</h1>
<livewire:molly-change-impact :delta-json="$deltaJson" />
@endsection
