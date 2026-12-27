<form class="eff-note-form p-4 space-y-4" method="POST" action="{{ route('notes.store') }}">
    @csrf
    <button type="submit">Save Note</button>
</form>
