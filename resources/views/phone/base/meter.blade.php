<native:column class="{{ \Sifrious\Molly\Phone\Styles::TIGHT }}" :ref="$ref">
    @if($label !== null)<native:text class="{{ \Sifrious\Molly\Phone\Styles::SMALL }}">{{ $label }}</native:text>@endif
    <native:progress-bar :value="$value" class="w-full" />
</native:column>
