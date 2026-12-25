<native:column class="{{ $tight ? \Sifrious\Molly\Phone\Styles::TIGHT : \Sifrious\Molly\Phone\Styles::STACK }}" :ref="$ref">
    @foreach($body as $block)
        @include($block['partial'], $block)
    @endforeach
</native:column>
