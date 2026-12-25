<native:column class="{{ \Sifrious\Molly\Phone\Styles::PLATE }}" :ref="$ref">
    @if($title !== null)
        <native:row class="{{ \Sifrious\Molly\Phone\Styles::PLATE_HEAD }}">
            <native:text class="flex-shrink {{ \Sifrious\Molly\Phone\Styles::LABEL }}">{{ $title }}</native:text>
            @foreach($right as $block)
                @include($block['partial'], $block)
            @endforeach
        </native:row>
    @endif
    <native:column class="{{ \Sifrious\Molly\Phone\Styles::PLATE_BODY }}">
        @foreach($body as $block)
            @include($block['partial'], $block)
        @endforeach
    </native:column>
</native:column>
