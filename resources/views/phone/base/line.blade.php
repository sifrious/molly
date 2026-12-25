@if($press !== null)
<native:pressable class="{{ \Sifrious\Molly\Phone\Styles::TOUCH }}" @press="{{ $press }}" :ref="$ref"><native:text class="{{ \Sifrious\Molly\Phone\Styles::RECIPES[$style] }}">{{ $text }}</native:text></native:pressable>
@else
<native:text class="{{ \Sifrious\Molly\Phone\Styles::RECIPES[$style] }}" :max-lines="$lines" :ref="$ref">{{ $text }}</native:text>
@endif
