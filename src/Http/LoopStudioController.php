<?php

namespace Sifrious\Molly\Http;

use Illuminate\Contracts\View\View;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Sifrious\Molly\Loop\CustomStepStore;

class LoopStudioController
{
    public function index(Request $request, CustomStepStore $store): View
    {
        $steps = $store->all();
        $previewRepo = trim((string) $request->query('preview_repo', base_path()));
        $previewTask = trim((string) $request->query('preview_task', ''));
        $previewFilesRaw = (string) $request->query('preview_files', '');
        $previewFiles = array_values(array_filter(array_map('trim', preg_split('/[\n,]+/', $previewFilesRaw) ?: [])));
        $previewStage = (string) $request->query('preview_stage', 'all');
        $isRepair = match ($previewStage) {
            'implement' => false,
            'repair' => true,
            default => null,
        };

        $resolved = $store->resolve($steps, $previewRepo, $previewTask, $previewFiles, $isRepair);

        return view('molly::loop-studio', [
            'steps' => $steps,
            'stepsPath' => $store->path(),
            'resolved' => $resolved,
            'previewRepo' => $previewRepo,
            'previewTask' => $previewTask,
            'previewFiles' => $previewFilesRaw,
            'previewStage' => $previewStage,
        ]);
    }

    public function store(Request $request, CustomStepStore $store): RedirectResponse
    {
        $data = $request->validate([
            'name' => ['required', 'string', 'max:200'],
            'scope_kind' => ['required', 'in:install,project,subset'],
            'scope_value' => ['nullable', 'string', 'max:1024'],
            'hook' => ['required', 'in:before_implement,during_implement,after_verify,before_repair,custom_stage'],
            'order' => ['nullable', 'integer', 'min:0', 'max:100000'],
            'instructions' => ['required', 'string', 'max:8000'],
            'model' => ['nullable', 'string', 'max:200'],
        ]);

        $step = $store->create($data);

        return redirect()->route('molly.loop.index')->with('status', 'Added loop step "'.$step['name'].'".');
    }

    public function update(Request $request, string $id, CustomStepStore $store): RedirectResponse
    {
        $data = $request->validate([
            'name' => ['required', 'string', 'max:200'],
            'scope_kind' => ['required', 'in:install,project,subset'],
            'scope_value' => ['nullable', 'string', 'max:1024'],
            'hook' => ['required', 'in:before_implement,during_implement,after_verify,before_repair,custom_stage'],
            'order' => ['nullable', 'integer', 'min:0', 'max:100000'],
            'instructions' => ['required', 'string', 'max:8000'],
            'model' => ['nullable', 'string', 'max:200'],
            'enabled' => ['nullable', 'boolean'],
        ]);

        $updated = $store->replaceStep($id, $data);
        abort_if($updated === null, 404);

        return redirect()->route('molly.loop.index')->with('status', 'Updated loop step "'.$updated['name'].'".');
    }

    public function toggle(string $id, CustomStepStore $store): RedirectResponse
    {
        abort_unless($store->toggle($id), 404);

        return redirect()->route('molly.loop.index')->with('status', 'Toggled loop step.');
    }

    public function move(Request $request, string $id, CustomStepStore $store): RedirectResponse
    {
        $direction = $request->input('direction') === 'up' ? 'up' : 'down';
        $store->move($id, $direction);

        return redirect()->route('molly.loop.index')->with('status', 'Reordered loop steps.');
    }

    public function destroy(string $id, CustomStepStore $store): RedirectResponse
    {
        abort_unless($store->delete($id), 404);

        return redirect()->route('molly.loop.index')->with('status', 'Removed loop step.');
    }
}
