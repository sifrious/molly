<?php

namespace Sifrious\Molly\Screens;

use JsonException;
use RuntimeException;

final readonly class ScreenPlan
{
    public const FILE = 'molly-screens.json';

    public const SCHEMA = 'molly.screen-plan/1';

    private const DEFAULT = [
        'schema' => self::SCHEMA,
        'clock' => '2026-01-15T15:00:00Z',
        'states' => [[
            'key' => 'seeded',
            'title' => 'Migrated and seeded',
            'description' => 'A new database after migrate and db:seed, signed out. Add molly-screens.json to describe more states.',
            'commands' => [['migrate:fresh', '--force'], ['db:seed', '--force']],
        ]],
        'exclude' => [['uri' => 'up', 'reason' => "Laravel's health page prints how long the request took, so its picture changes every time."]],
    ];

    /**
     * @param  array<string, string>  $environment
     * @param  list<array{key: string, width: int, height: int, color_scheme?: string}>  $viewports
     * @param  list<array{key: string, title: string, description: string, commands: list<list<string>>, manifest: ?list<string>, start: list<string>, viewports: list<string>}>  $states
     * @param  list<array{route?: string, uri?: string, reason: string}>  $exclude
     * @param  array<string, list<string>>  $variants
     * @param  list<array{route: string, key: string, steps: list<array<string, string>>}>  $interactions
     */
    private function __construct(
        public string $clock,
        public array $environment,
        public array $viewports,
        public array $states,
        public array $exclude,
        public array $variants,
        public array $interactions,
        public int $maxPerRoute,
        public string $sha256,
        public bool $isDefault,
    ) {}

    public static function load(string $root): self
    {
        $path = $root.'/'.self::FILE;
        if (! is_file($path)) {
            return self::from(self::DEFAULT, true);
        }
        try {
            $plan = json_decode((string) file_get_contents($path), true, flags: JSON_THROW_ON_ERROR);
        } catch (JsonException $exception) {
            throw self::invalid('it is not valid JSON ('.$exception->getMessage().')');
        }

        return self::from(is_array($plan) ? $plan : [], false);
    }

    /** @param  array<string, mixed>  $plan */
    private static function from(array $plan, bool $isDefault): self
    {
        ($plan['schema'] ?? null) === self::SCHEMA || throw self::invalid('"schema" must be "'.self::SCHEMA.'"');
        $clock = (string) ($plan['clock'] ?? '');
        preg_match('/\A\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z\z/', $clock) === 1 || throw self::invalid('"clock" must be a UTC time such as 2026-01-15T15:00:00Z');
        $viewports = self::viewports($plan['viewports'] ?? [['key' => 'desktop', 'width' => 1440, 'height' => 1000], ['key' => 'mobile', 'width' => 390, 'height' => 844]]);
        $environment = [];
        foreach ((array) ($plan['environment'] ?? []) as $name => $value) {
            TargetApp::reserves((string) $name) && throw self::invalid('"environment" cannot set '.$name.'. Molly sets it to keep the capture away from your data');
            $environment[(string) $name] = (string) $value;
        }
        ksort($environment);
        foreach ((array) ($plan['exclude'] ?? []) as $rule) {
            (isset($rule['route']) || isset($rule['uri'])) && trim((string) ($rule['reason'] ?? '')) !== '' || throw self::invalid('each "exclude" entry needs a "route" or "uri" pattern and a "reason"');
        }
        $maxPerRoute = (int) ($plan['max_per_route'] ?? 1);
        $maxPerRoute >= 1 || throw self::invalid('"max_per_route" must be 1 or more');

        return new self(
            $clock,
            $environment,
            $viewports,
            self::states($plan['states'] ?? [], array_column($viewports, 'key')),
            array_values((array) ($plan['exclude'] ?? [])),
            (array) ($plan['variants'] ?? []),
            self::interactions((array) ($plan['interactions'] ?? [])),
            $maxPerRoute,
            hash('sha256', json_encode($plan, JSON_THROW_ON_ERROR | JSON_UNESCAPED_SLASHES)),
            $isDefault,
        );
    }

    /** @return list<array{key: string, width: int, height: int, color_scheme?: string}> */
    private static function viewports(mixed $viewports): array
    {
        is_array($viewports) && $viewports !== [] || throw self::invalid('"viewports" needs at least one size');
        foreach ($viewports as $viewport) {
            self::key($viewport['key'] ?? null, 'viewport');
            ($viewport['width'] ?? 0) >= 200 && ($viewport['height'] ?? 0) >= 200 || throw self::invalid('viewport "'.$viewport['key'].'" needs a width and height of 200 or more');
        }

        return array_values($viewports);
    }

    /**
     * @param  list<string>  $viewportKeys
     * @return list<array{key: string, title: string, description: string, commands: list<list<string>>, manifest: ?list<string>, start: list<string>, viewports: list<string>}>
     */
    private static function states(mixed $states, array $viewportKeys): array
    {
        is_array($states) && $states !== [] || throw self::invalid('"states" needs at least one state');
        $normal = [];
        foreach ($states as $state) {
            $key = self::key($state['key'] ?? null, 'state');
            isset($normal[$key]) && throw self::invalid('state "'.$key.'" is listed twice');
            $commands = array_map(fn (mixed $command): array => array_map(strval(...), (array) $command), (array) ($state['commands'] ?? []));
            $commands !== [] || throw self::invalid('state "'.$key.'" has no "commands", so its database would be empty');
            $chosen = array_values((array) ($state['viewports'] ?? $viewportKeys));
            $unknown = array_diff($chosen, $viewportKeys);
            $unknown === [] || throw self::invalid('state "'.$key.'" names the viewport "'.reset($unknown).'", which is not in "viewports"');
            $normal[$key] = [
                'key' => $key,
                'title' => (string) ($state['title'] ?? $key),
                'description' => (string) ($state['description'] ?? ''),
                'commands' => array_values($commands),
                'manifest' => isset($state['manifest']) ? array_map(strval(...), (array) $state['manifest']) : null,
                'start' => array_values((array) ($state['start'] ?? ['/'])),
                'viewports' => $chosen,
            ];
        }

        return array_values($normal);
    }

    /**
     * @param  array<int, mixed>  $interactions
     * @return list<array{route: string, key: string, steps: list<array<string, string>>}>
     */
    private static function interactions(array $interactions): array
    {
        foreach ($interactions as $interaction) {
            self::key($interaction['key'] ?? null, 'interaction');
            isset($interaction['route']) && ($interaction['steps'] ?? []) !== [] || throw self::invalid('interaction "'.$interaction['key'].'" needs a "route" and "steps"');
        }

        return array_values($interactions);
    }

    private static function key(mixed $key, string $kind): string
    {
        is_string($key) && preg_match('/\A[a-z0-9][a-z0-9-]{0,59}\z/', $key) === 1 || throw self::invalid('every '.$kind.' needs a "key" of lowercase letters, digits and hyphens');

        return $key;
    }

    private static function invalid(string $reason): RuntimeException
    {
        return new RuntimeException('SCREEN_PLAN_INVALID: '.self::FILE.' cannot be used: '.$reason.'.');
    }
}
