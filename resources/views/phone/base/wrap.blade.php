<native:row class="{{ \Sifrious\Molly\Phone\Styles::WRAP }}" :ref="$ref">
    @foreach($body as $block)
        @include($block['partial'], $block)
    @endforeach
</native:row>
