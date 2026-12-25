<native:pressable class="{{ \Sifrious\Molly\Phone\Styles::TOUCH }}" @press="{{ $press }}" a11y-label="{{ $title }}" a11y-hint="Opens the ticket">
    @include($chip['partial'], [...$chip, 'ref' => null])
</native:pressable>
