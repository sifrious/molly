@foreach($assets['fonts'] as $font)
    <link rel="preload" href="{{ route('molly.assets', ['path' => $font]) }}" as="font" type="font/woff2" crossorigin>
@endforeach
@foreach($assets['styles'] as $style)
    <link rel="stylesheet" href="{{ route('molly.assets', ['path' => $style]) }}">
@endforeach
