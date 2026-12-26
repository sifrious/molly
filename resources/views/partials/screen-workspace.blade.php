<form class="plate" method="get" action="{{ route('molly.screens.index') }}">
    <div class="plate-body field-row">
        <div>
            <label for="workspace">Workspace</label>
            <input class="field" id="workspace" name="workspace" value="{{ $workspace }}" required maxlength="4096" aria-describedby="workspace-help">
        </div>
        <button class="button" type="submit">Open catalogue</button>
        <p class="hint" id="workspace-help">Molly reads <code>.molly/screens/catalog.json</code> in this directory.</p>
    </div>
</form>
