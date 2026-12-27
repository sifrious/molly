@php($assets = app(\Sifrious\Molly\Http\UiAssets::class)->entry())
<!doctype html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>Molly</title>
    @include('molly::assets')
    @foreach($assets['scripts'] as $script)
    <script type="module" src="{{ route('molly.assets', ['path' => $script]) }}"></script>
    @endforeach
    @inertiaHead
</head>
<body>
@include('molly::status-bar')
@inertia
@isset($baseline)
<noscript>@include($baseline)</noscript>
@endisset
</body>
</html>
