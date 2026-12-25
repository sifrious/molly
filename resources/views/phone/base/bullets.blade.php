<native:column class="{{ \Sifrious\Molly\Phone\Styles::TIGHT }}" :ref="$ref">
    @foreach($items as $index => $item)
        <native:row class="w-full gap-2 items-start">
            <native:text class="{{ \Sifrious\Molly\Phone\Styles::MUTED }}">{{ $numbered ? ($index + 1).'.' : '•' }}</native:text>
            <native:column class="flex-1 gap-1">
                @foreach($item as $block)
                    @include($block['partial'], $block)
                @endforeach
            </native:column>
        </native:row>
    @endforeach
</native:column>
