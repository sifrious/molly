<native:column class="w-full gap-2 p-3 border {{ $wrong ? 'bg-theme-pop-tint border-theme-pop border-dashed' : 'bg-theme-surface border-theme-outline' }}" :ref="$ref">
    @if($title !== null)<native:text class="{{ \Sifrious\Molly\Phone\Styles::SUBHEADING }}">{{ $title }}</native:text>@endif
    @foreach($body as $block)
        @include($block['partial'], $block)
    @endforeach
</native:column>
