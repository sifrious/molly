<?php

namespace Sifrious\Molly\Http;

use Closure;
use Illuminate\Contracts\View\View;
use Illuminate\Http\Request;
use Sifrious\Molly\Screens\ScreenCatalog;
use Symfony\Component\HttpFoundation\BinaryFileResponse;

class ScreenController
{
    public function index(Request $request): View
    {
        $catalog = $this->catalog($request);
        if ($catalog->problem !== null) {
            return $this->problem($catalog);
        }

        $filters = $this->chosen($request, array_keys(ScreenCatalog::FILTERS));
        $matching = collect($catalog->matching($filters));
        [$routes, $views] = $matching->partition('kind', 'route');

        return view('molly::screens', [
            ...$this->shared($catalog),
            'filters' => $filters,
            'options' => $catalog->options(),
            'counts' => $catalog->counts(),
            'groups' => $routes->groupBy('group'),
            'routes' => $routes,
            'views' => $views,
            'blockers' => $matching->isEmpty() ? $catalog->explainNoMatch($filters) : [],
        ]);
    }

    public function show(Request $request, string $slug): View
    {
        $catalog = $this->catalog($request);
        if ($catalog->problem !== null) {
            return $this->problem($catalog);
        }

        $screen = $catalog->find($slug);
        abort_if($screen === null, 404);

        $wanted = $this->chosen($request, ['state', 'persona', 'viewport', 'number']);
        $captures = $screen['captures'];
        $selected = $catalog->best(array_values(array_filter(
            $catalog->captures($screen, $wanted),
            fn (array $capture): bool => ! isset($wanted['number']) || (string) $capture['number'] === $wanted['number'],
        )));

        return view('molly::screen', [
            ...$this->shared($catalog),
            ...$catalog->neighbours($slug),
            'screen' => $screen,
            'wanted' => $wanted,
            'selected' => $selected,
            'persona' => $wanted['persona'] ?? $selected['persona'] ?? $captures[0]['persona'] ?? null,
            'renderedBy' => array_values(array_filter(array_map($catalog->route(...), $screen['kind'] === 'view' ? $screen['linked_from'] : []))),
            'sameApp' => realpath($catalog->workspace) === realpath(base_path()),
        ]);
    }

    public function image(Request $request, string $sha256): BinaryFileResponse
    {
        $path = $this->catalog($request)->imagePath($sha256);
        abort_if($path === null, 404);

        return response()->file($path, ['Content-Type' => 'image/png', 'X-Content-Type-Options' => 'nosniff'])
            ->setPrivate()
            ->setMaxAge(31536000)
            ->setImmutable();
    }

    private function catalog(Request $request): ScreenCatalog
    {
        return ScreenCatalog::read($this->chosen($request, ['workspace'])['workspace'] ?? base_path());
    }

    private function problem(ScreenCatalog $catalog): View
    {
        return view('molly::screens', ['catalog' => $catalog, 'workspace' => $catalog->workspace]);
    }

    /**
     * @param  list<string>  $keys
     * @return array<string, string>
     */
    private function chosen(Request $request, array $keys): array
    {
        return array_filter(array_intersect_key($request->query(), array_flip($keys)), fn (mixed $value): bool => is_string($value) && trim($value) !== '');
    }

    /** @return array{catalog: ScreenCatalog, workspace: string, link: Closure, image: Closure} */
    private function shared(ScreenCatalog $catalog): array
    {
        $workspace = $catalog->workspace;

        return [
            'catalog' => $catalog,
            'workspace' => $workspace,
            'link' => fn (array $screen, ?array $capture = null): string => route('molly.screens.show', [
                'slug' => $screen['slug'],
                'workspace' => $workspace,
                ...($capture === null ? [] : array_filter([
                    'state' => $capture['state'],
                    'persona' => $capture['persona'],
                    'viewport' => $capture['viewport'],
                    'number' => $capture['number'] > 1 ? $capture['number'] : null,
                ])),
            ]),
            'image' => fn (array $capture): string => route('molly.screens.image', ['sha256' => $capture['image'], 'workspace' => $workspace]),
        ];
    }
}
