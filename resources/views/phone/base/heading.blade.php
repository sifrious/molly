<native:column class="w-full gap-2" :ref="$ref">
    @if($kicker !== null)<native:text class="{{ \Sifrious\Molly\Phone\Styles::LABEL }}">{{ $kicker }}</native:text>@endif
    <native:text class="{{ \Sifrious\Molly\Phone\Styles::TITLE }}">{{ $title }}</native:text>
    @if($lede !== null)<native:text class="{{ \Sifrious\Molly\Phone\Styles::SOFT }}">{{ $lede }}</native:text>@endif
</native:column>
