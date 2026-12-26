@php($tone = ['captured' => 'check-passed', 'rendered' => 'check-passed', 'partial' => 'run-review', 'failed' => 'check-failed', 'excluded' => 'run-stopped', 'redirects' => 'run-stopped', 'not_html' => 'run-stopped'][$status] ?? 'check-unknown')
<span class="chip {{ $tone }}">{{ \Sifrious\Molly\Screens\ScreenCatalog::label($status) }}</span>
