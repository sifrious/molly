@if($name === $text)
<native:text class="text-xs text-theme-pop-ink" :ref="$ref">{{ $text }}</native:text>
@else
<native:accordion :expanded="$open" :ref="$ref">
    <native:accordion-header><native:text class="text-xs font-semibold text-theme-pop-ink">{{ $name }}</native:text></native:accordion-header>
    <native:accordion-content><native:text class="text-xs text-theme-pop-ink whitespace-pre-wrap">{{ $text }}</native:text></native:accordion-content>
</native:accordion>
@endif
