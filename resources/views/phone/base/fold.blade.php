<native:accordion :expanded="$open" :ref="$ref">
    <native:accordion-header>
        <native:column class="flex-1 gap-1">
            <native:text class="{{ \Sifrious\Molly\Phone\Styles::STRONG }}">{{ $title }}</native:text>
            @if($note !== null)<native:text class="{{ \Sifrious\Molly\Phone\Styles::SMALL }}">{{ $note }}</native:text>@endif
        </native:column>
    </native:accordion-header>
    <native:accordion-content>
        <native:column class="w-full gap-3 pt-2 pb-3">
            @foreach($body as $block)
                @include($block['partial'], $block)
            @endforeach
        </native:column>
    </native:accordion-content>
</native:accordion>
