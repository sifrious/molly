@extends('molly::layout')
@section('title', 'Phone components')
@section('content')
<style>
.n-phone{ {{ \Sifrious\Molly\Phone\ThemeTokens::css('light') }}width:100%;max-width:390px;background:var(--n-background);color:var(--n-on-surface);border:1px solid var(--line);border-radius:0;padding:16px;font:400 14px/1.4 system-ui,sans-serif;overflow:hidden;box-sizing:border-box}
.n-phone--dark{ {{ \Sifrious\Molly\Phone\ThemeTokens::css('dark') }}}
.n-phone *{box-sizing:border-box;border-color:var(--n-outline-variant)}
.n-column,.n-scroll,.n-stack{display:flex;flex-direction:column}
.n-row{display:flex;flex-direction:row;align-items:center}
.n-scroll--across{overflow-x:auto}
.n-scroll--across>*{flex-shrink:0}
.n-spacer{flex:1}
.n-divider{height:1px;width:100%;background:var(--n-outline-variant)}
.n-text{min-width:0;overflow-wrap:anywhere;white-space:normal}
.n-text--clamp{display:-webkit-box;-webkit-box-orient:vertical;overflow:hidden}
.n-icon{line-height:1}
.n-image{display:block;max-width:100%}
.n-button{display:inline-flex;align-items:center;justify-content:center;gap:4px;min-height:44px;padding:0 16px;border-radius:0;font-weight:600;align-self:flex-start;background:var(--n-primary);color:var(--n-on-primary)}
.n-button--secondary{background:var(--n-secondary);color:var(--n-on-secondary)}
.n-button--destructive{background:var(--n-destructive);color:var(--n-on-destructive)}
.n-button--ghost{background:transparent;color:var(--n-on-surface-variant)}
.n-button--sm{min-height:36px;padding:0 12px;font-size:13px}
.n-off{opacity:.45}
.n-field{display:flex;flex-direction:column;gap:4px;width:100%}
.n-label{font-size:12px;font-weight:500;color:var(--n-on-surface-variant)}
.n-input{display:block;min-height:44px;padding:11px 12px;border:1px solid var(--n-outline)!important;border-radius:0;background:var(--n-surface);overflow-wrap:anywhere}
.n-input--area{min-height:88px;white-space:pre-wrap}
.n-input--select::after{content:"⌄";float:right}
.n-input--error{border-color:var(--n-failed)!important}
.n-hint{color:var(--n-on-surface-faint)}
.n-support{font-size:12px;color:var(--n-on-surface-variant)}
.n-support--error{color:var(--n-failed)}
.n-choice{display:flex;align-items:center;gap:10px;min-height:44px}
.n-choice small{display:block;color:var(--n-on-surface-variant)}
.n-check,.n-radio{flex:none;width:20px;height:20px;border:2px solid var(--n-outline)!important;border-radius:0}
.n-radio{border-radius:50%}
.n-check.is-on,.n-radio.is-on{background:var(--n-primary);border-color:var(--n-primary)!important}
.n-switch{flex:none;order:2;margin-left:auto;width:44px;height:26px;border-radius:0;background:var(--n-outline);position:relative}
.n-switch::after{content:"";position:absolute;top:3px;left:3px;width:20px;height:20px;border-radius:50%;background:var(--n-surface)}
.n-switch.is-on{background:var(--n-primary)}
.n-switch.is-on::after{left:21px}
.n-bar{width:100%;height:6px;border-radius:0;background:var(--n-surface-variant);overflow:hidden}
.n-bar span{display:block;height:100%;background:var(--n-primary)}
.n-spinner{width:20px;height:20px;border:2px solid var(--n-outline-variant);border-top-color:var(--n-primary)!important;border-radius:50%}
.n-accordion__header{display:flex;align-items:center;min-height:44px}
.n-accordion__header::after{content:"⌄";margin-left:auto;padding-left:8px;color:var(--n-on-surface-variant)}
.n-accordion[open]>.n-accordion__header::after{content:"⌃"}
.n-sheet{display:flex;flex-direction:column;gap:8px;padding-top:12px;border-radius:16px 16px 0 0;background:var(--n-surface);border:1px solid var(--n-outline-variant)}
.n-sheet>strong{padding:0 16px}
.n-sheet--closed{display:none}
.n-gallery{display:grid;grid-template-columns:minmax(0,15rem) minmax(0,1fr);gap:24px;align-items:start}
.n-gallery__list{display:flex;flex-direction:column;gap:2px;max-height:80vh;overflow-y:auto;position:sticky;top:12px}
.n-gallery__list a{padding:8px 4px;overflow-wrap:anywhere}
.n-gallery__list a[aria-current=true]{font-weight:700;border-left:3px solid var(--pop);padding-left:8px}
.n-pair{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,390px);gap:24px;align-items:start;padding:12px 0 24px;border-top:1px solid var(--line)}
.n-pair h3{font-size:13px;margin:0 0 8px}
.n-pair__web{min-width:0;overflow-x:auto}
@media (max-width:1100px){.n-gallery,.n-pair{grid-template-columns:minmax(0,1fr)}.n-gallery__list{max-height:16rem;position:static}}
</style>
<div class="head">
    <h1 class="display">Phone components</h1>
    <p class="lede">Each Molly component beside its phone twin, drawn from the same sample data. The twin is a preview of the NativePHP version, not a phone screenshot.</p>
</div>
<p>{{ $counts['all'] }} components: {{ $counts['twins'] }} have a phone twin, {{ $counts['mac'] }} are native Mac views already, and {{ $counts['none'] }} have a reason not to have one.</p>
<form method="get" action="{{ route('molly.phone-components') }}">
    <label>Group <select name="group">@foreach($groups as $value => $label)<option value="{{ $value }}" @selected($value === $group)>{{ $label }}</option>@endforeach</select></label>
    <label><input type="checkbox" name="dark" value="1" @checked($dark)> Dark phone</label>
    <button type="submit">Show</button>
</form>
<div class="n-gallery">
    <nav class="n-gallery__list" aria-label="Components">
        @foreach($rows as $component => $row)
            <a href="{{ route('molly.phone-components', array_filter(['group' => $group, 'component' => $component, 'dark' => $dark ? 1 : null])) }}" aria-current="{{ $component === $shown['component'] ? 'true' : 'false' }}">{{ $component }}@if($row['native'] === null) (no twin)@endif</a>
        @endforeach
    </nav>
    <section aria-labelledby="shown">
        <h2 id="shown"><code>{{ $shown['component'] }}</code></h2>
        <p class="muted">{{ ucfirst($shown['level']) }}</p>
        @if($shown['about'])<p>{{ $shown['about'] }}</p>@endif
        @if($shown['reason'])<p><strong>No phone twin.</strong> {{ $shown['reason'] }}</p>@endif
        @if($shown['differs'])<p><strong>On the phone:</strong> {{ $shown['differs'] }}</p>@endif
        @if($shown['left_out'] !== [])
            <details><summary>Left out on the phone</summary><ul>@foreach($shown['left_out'] as $name => $why)<li><code>{{ $name }}</code>: {{ $why }}</li>@endforeach</ul></details>
        @endif
        @if($shown['native'])<p class="muted">Record <code>{{ $shown['native'] }}</code>, partial <code>{{ $shown['partial'] }}</code></p>@endif
        @foreach($shown['variants'] as $name => $variant)
            <div class="n-pair">
                <div class="n-pair__web">
                    <h3>Web, {{ $name }}</h3>
                    @if($variant['web'] === null)<p class="muted">{{ $variant['missing'] }}</p>@else<div inert x-ignore>{{ $variant['web'] }}</div>@endif
                </div>
                <div>
                    <h3>Phone, {{ $name }}</h3>
                    <div class="n-phone{{ $dark ? ' n-phone--dark' : '' }}">{{ $variant['native'] }}</div>
                </div>
            </div>
        @endforeach
    </section>
</div>
@endsection
