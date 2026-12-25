<native:scroll-view class="w-full" :ref="$ref">
    <native:column class="w-full bg-theme-surface border-b border-theme-outline">
        <native:text class="px-4 pt-3 {{ \Sifrious\Molly\Phone\Styles::HEADING }}">MOLLY.local</native:text>
        <native:scroll-view horizontal class="w-full">
            <native:row class="gap-4 px-4">
                @foreach($nav as $item)
                    <native:pressable class="{{ \Sifrious\Molly\Phone\Styles::TOUCH }} {{ $item['current'] ? 'border-b-2 border-theme-on-surface' : '' }}" @press="{{ $item['press'] }}">
                        <native:text class="text-xs uppercase {{ $item['current'] ? 'font-semibold text-theme-on-surface' : 'text-theme-on-surface-soft' }}">{{ $item['label'] }}{{ ($item['count'] ?? 0) > 0 ? ' ('.$item['count'].')' : '' }}</native:text>
                    </native:pressable>
                @endforeach
            </native:row>
        </native:scroll-view>
    </native:column>
    <native:column class="{{ \Sifrious\Molly\Phone\Styles::PAGE }}">
        @if($notice !== null)<native:column class="w-full p-3 bg-theme-surface border border-theme-outline"><native:text class="{{ \Sifrious\Molly\Phone\Styles::BODY }}">{{ $notice }}</native:text></native:column>@endif
        @if($errors !== [])
            <native:column class="w-full gap-1 p-3 bg-theme-pop-tint border border-dashed border-theme-pop">
                @foreach($errors as $error)
                    <native:text class="text-sm text-theme-pop-ink">{{ $error }}</native:text>
                @endforeach
            </native:column>
        @endif
        @foreach($body as $block)
        @include($block['partial'], $block)
    @endforeach
        <native:text class="{{ \Sifrious\Molly\Phone\Styles::SMALL }}">{{ \Sifrious\Molly\Phone\Base\Page::FOOTER }}</native:text>
    </native:column>
</native:scroll-view>
