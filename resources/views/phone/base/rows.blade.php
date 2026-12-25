<native:column class="w-full" :ref="$ref">
    @if($caption !== null)<native:text class="pb-2 {{ \Sifrious\Molly\Phone\Styles::LABEL }}">{{ $caption }}</native:text>@endif
    @if($rows === [] && $empty !== null)<native:text class="{{ \Sifrious\Molly\Phone\Styles::MUTED }}">{{ $empty }}</native:text>@endif
    @foreach($rows as $row)
        @include($row['partial'], $row)
    @endforeach
</native:column>
