@php($assets = app(\Sifrious\Molly\Http\UiAssets::class)->entry())
<!doctype html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>Molly</title>
    @foreach($assets['fonts'] as $font)
    <link rel="preload" href="{{ route('molly.assets', ['path' => $font]) }}" as="font" type="font/woff2" crossorigin>
    @endforeach
    @foreach($assets['styles'] as $style)
    <link rel="stylesheet" href="{{ route('molly.assets', ['path' => $style]) }}">
    @endforeach
    @foreach($assets['scripts'] as $script)
    <script type="module" src="{{ route('molly.assets', ['path' => $script]) }}"></script>
    @endforeach
    @inertiaHead
</head>
<body>
@include('molly::status-bar')
@inertia
</body>
</html>
