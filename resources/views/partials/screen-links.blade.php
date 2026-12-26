@php($visible = 12)
@if($ids === [])
<p class="muted">{{ $none }}</p>
@else
@foreach(array_filter([array_slice($ids, 0, $visible), array_slice($ids, $visible)]) as $part)
@if(! $loop->first)
<details class="screen-more"><summary>Show {{ count($part) }} more</summary>
@endif
<ul class="screen-links">
    @foreach($part as $id)
    @php($target = $catalog->route($id))
    <li>@if($target)<a href="{{ $link($target) }}">{{ $id }}</a>@else{{ $id }} <span class="muted">(not in this catalogue)</span>@endif</li>
    @endforeach
</ul>
@if(! $loop->first)
</details>
@endif
@endforeach
@endif
