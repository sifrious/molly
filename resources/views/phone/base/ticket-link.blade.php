<native:pressable class="{{ \Sifrious\Molly\Phone\Styles::TOUCH }}" @press="{{ $press }}" a11y-hint="Opens the ticket" :ref="$ref">
    <native:text class="{{ \Sifrious\Molly\Phone\Styles::LINK }}">{{ $label ?? $key }}</native:text>
</native:pressable>
