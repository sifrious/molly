<native:text class="text-sm leading-normal {{ in_array($value, [1, 2], true) ? 'font-semibold' : '' }} {{ $value === 1 ? 'text-theme-pop-ink' : 'text-theme-on-surface' }}">{{ $label }}</native:text>
