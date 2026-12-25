<native:column class="{{ \Sifrious\Molly\Phone\Styles::STACK }}" :ref="$ref">
    @foreach($pairs as $pair)
        <native:column class="{{ \Sifrious\Molly\Phone\Styles::TIGHT }}">
            <native:text class="{{ \Sifrious\Molly\Phone\Styles::LABEL }}">{{ $pair['label'] }}</native:text>
            @foreach($pair['body'] as $block)
                @include($block['partial'], $block)
            @endforeach
        </native:column>
    @endforeach
</native:column>
