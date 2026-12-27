@php($assets = app(\Sifrious\Molly\Http\UiAssets::class)->entry())
<!doctype html>
<html lang="en">
<head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <title>@yield('title', 'Molly') | Molly</title>
    @livewireStyles
    @include('molly::assets')
    @yield('head')
</head>
<body>
<a class="skip" href="#content">Skip to content</a>
@include('molly::status-bar')
<header class="masthead">
    <div class="masthead-inner">
        <a class="wordmark" href="{{ route('molly.tasks.index') }}">MOLLY<em>.local</em></a>
        <nav aria-label="Molly">
            @foreach(\Sifrious\Molly\Http\Navigation::items() as $item)
            <a href="{{ $item['href'] }}" @if(url()->current() === $item['href']) aria-current="page" @endif>{{ $item['label'] }}@if($item['count'] ?? 0) <span class="count">{{ $item['count'] }}</span>@endif</a>
            @endforeach
        </nav>
    </div>
</header>
<main id="content" class="page sheet">
    @if(session('status'))<p class="notice" role="status">{{ session('status') }}</p>@endif
    @if($errors->any())<div class="notice errors" role="alert"><h2>Check the request</h2><ul>@foreach($errors->all() as $error)<li>{{ $error }}</li>@endforeach</ul></div>@endif
    @yield('content')
</main>
<footer class="footer"><p>Molly runs code with your local user's permissions. Review changed files and assertions before accepting a result.</p></footer>
@livewireScripts
@fluxScripts
</body>
</html>
