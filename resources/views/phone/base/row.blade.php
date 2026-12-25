<native:column class="w-full gap-1 py-3 border-b border-theme-outline-variant{{ $selected ? ' px-2 bg-theme-surface-variant' : '' }}" :ref="$ref">
    @if($press !== null)
        <native:pressable class="w-full min-h-[44] justify-center gap-1" @press="{{ $press }}">
            @foreach($lead as $block)
                @include($block['partial'], $block)
            @endforeach
        </native:pressable>
    @else
        @foreach($lead as $block)
            @include($block['partial'], $block)
        @endforeach
    @endif
    @foreach($cells as $cell)
        <native:row class="w-full gap-2 items-start">
            @if($cell['label'] !== null)<native:text class="w-[96] flex-shrink-0 {{ \Sifrious\Molly\Phone\Styles::SMALL }}">{{ $cell['label'] }}</native:text>@endif
            <native:column class="flex-1 gap-1">
                @foreach($cell['body'] as $block)
                    @include($block['partial'], $block)
                @endforeach
            </native:column>
        </native:row>
    @endforeach
    @foreach($more as $block)
        @include($block['partial'], $block)
    @endforeach
</native:column>
