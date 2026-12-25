<native:column class="{{ \Sifrious\Molly\Phone\Styles::TIGHT }}" :ref="$ref">
    <native:text class="{{ \Sifrious\Molly\Phone\Styles::BODY }} whitespace-pre-line select-text">{{ $text }}</native:text>
    @if($toggle !== null)
        @include($toggle['partial'], $toggle)
    @endif
</native:column>
