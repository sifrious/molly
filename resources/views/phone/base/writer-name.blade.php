<native:column class="{{ \Sifrious\Molly\Phone\Styles::TIGHT }}" :ref="$ref">
    <native:row class="{{ \Sifrious\Molly\Phone\Styles::WRAP }}">
        @include($chip['partial'], $chip)
        <native:text class="flex-shrink {{ \Sifrious\Molly\Phone\Styles::BODY }}">{{ $name }}</native:text>
    </native:row>
    @if($detail !== null)<native:text class="{{ \Sifrious\Molly\Phone\Styles::SMALL }}">{{ $detail }}</native:text>@endif
    @if($orb !== null)<native:text class="{{ \Sifrious\Molly\Phone\Styles::SMALL }}">On the Orb {{ $orb }}</native:text>@endif
</native:column>
