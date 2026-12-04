<?php

declare(strict_types=1);

namespace Sifrious\Molly\Complexity\Structure;

use UnexpectedValueException;

/**
 * Every class-like body and every function with a body in one token stream, in source order,
 * with a symbol name. Classes, interfaces, traits, enums and functions take their namespace-
 * qualified name and methods are Class::method. Closures and arrow functions are named
 * {closure#n}, and anonymous classes {class@anonymous#n}, after the symbol enclosing them
 * ({main} at file level), numbered in source order within it. A name that repeats in one
 * file, such as a function declared in both branches of an if, gets #2, #3 and so on.
 *
 * @phpstan-type Scope array{kind: 'class'|'function', keyword: int, open: int, close: int, symbol: string, function: 'function'|'method'|'closure'|'arrow_function'|null}
 */
final class Scopes
{
    private const string READING = 'reading a declaration';

    private const array AMPERSAND = [T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG, T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG];

    public function __construct(private readonly TokenStream $stream) {}

    /**
     * @return list<Scope>
     *
     * @throws UnexpectedValueException
     */
    public function all(): array
    {
        $named = [];
        $enclosing = [];
        $ordinals = [];
        $seen = [];

        foreach ($this->find() as $scope) {
            while ($enclosing !== [] && end($enclosing)['close'] < $scope['keyword']) {
                array_pop($enclosing);
            }
            $scope = $this->name($scope, $enclosing === [] ? null : end($enclosing), $ordinals);
            $seen[$scope['symbol']] = ($seen[$scope['symbol']] ?? 0) + 1;
            if ($seen[$scope['symbol']] > 1) {
                $scope['symbol'] .= '#'.$seen[$scope['symbol']];
            }
            $named[] = $scope;
            $enclosing[] = $scope;
        }

        return $named;
    }

    /**
     * @return list<array{kind: 'class'|'function', keyword: int, open: int, close: int, name: string|null, arrow: bool, namespace: string}>
     */
    private function find(): array
    {
        $scopes = [];
        $namespace = '';
        $namespaceEnd = PHP_INT_MAX;

        for ($index = 0; $index < $this->stream->count(); $index++) {
            if ($index > $namespaceEnd) {
                [$namespace, $namespaceEnd] = ['', PHP_INT_MAX];
            }
            if ($this->stream->is($index, T_NAMESPACE)) {
                [$namespace, $namespaceEnd] = $this->namespaceAt($index);

                continue;
            }

            $scope = match (true) {
                $this->stream->is($index, [T_CLASS, T_INTERFACE, T_TRAIT, T_ENUM]) => $this->classAt($index),
                $this->stream->is($index, T_FUNCTION) => $this->functionAt($index),
                $this->stream->is($index, T_FN) => $this->arrowAt($index),
                default => null,
            };
            if ($scope !== null) {
                $scopes[] = [...$scope, 'namespace' => $namespace];
            }
        }

        return $scopes;
    }

    /**
     * @param  array{kind: 'class'|'function', keyword: int, open: int, close: int, name: string|null, arrow: bool, namespace: string}  $scope
     * @param  array{symbol: string, kind: string}|null  $parent
     * @param  array<string, int>  $ordinals
     * @return Scope
     */
    private function name(array $scope, ?array $parent, array &$ordinals): array
    {
        $owner = $parent['symbol'] ?? '{main}';
        $qualified = $scope['namespace'] === '' ? (string) $scope['name'] : $scope['namespace'].'\\'.$scope['name'];
        $next = function (string $kind) use ($owner, &$ordinals): int {
            return $ordinals[$owner.' '.$kind] = ($ordinals[$owner.' '.$kind] ?? 0) + 1;
        };

        [$symbol, $function] = match (true) {
            $scope['kind'] === 'class' && $scope['name'] !== null => [$qualified, null],
            $scope['kind'] === 'class' => [$owner.'{class@anonymous#'.$next('class').'}', null],
            $scope['arrow'] => [$owner.'{closure#'.$next('closure').'}', 'arrow_function'],
            $scope['name'] === null => [$owner.'{closure#'.$next('closure').'}', 'closure'],
            ($parent['kind'] ?? null) === 'class' => [$owner.'::'.$scope['name'], 'method'],
            default => [$qualified, 'function'],
        };

        return [
            'kind' => $scope['kind'],
            'keyword' => $scope['keyword'],
            'open' => $scope['open'],
            'close' => $scope['close'],
            'symbol' => $symbol,
            'function' => $function,
        ];
    }

    /**
     * @return array{0: string, 1: int} the namespace name and the last token it covers
     */
    private function namespaceAt(int $index): array
    {
        $name = '';
        for ($next = $index + 1; $next < $this->stream->count(); $next++) {
            if ($this->stream->is($next, '{')) {
                return [$name, $this->stream->requireCloser($next, self::READING)];
            }
            if ($this->stream->is($next, [';', T_CLOSE_TAG])) {
                break;
            }
            $name .= $this->stream->tokens[$next]->text;
        }

        return [$name, PHP_INT_MAX];
    }

    /**
     * @return array{kind: 'class', keyword: int, open: int, close: int, name: string|null, arrow: false}
     */
    private function classAt(int $index): array
    {
        $name = $this->stream->is($index + 1, T_STRING) ? $this->stream->tokens[$index + 1]->text : null;
        $open = $index + 1;
        while ($open < $this->stream->count() && ! $this->stream->is($open, '{')) {
            $open = ($this->stream->closer($open) ?? $open) + 1;
        }

        return ['kind' => 'class', 'keyword' => $index, 'open' => $open, 'close' => $this->stream->requireCloser($open, self::READING), 'name' => $name, 'arrow' => false];
    }

    /**
     * A function, method or closure with a body; null for an abstract or interface method,
     * and for the `function` keyword of a `use function` import.
     *
     * @return array{kind: 'function', keyword: int, open: int, close: int, name: string|null, arrow: false}|null
     */
    private function functionAt(int $index): ?array
    {
        $next = $this->stream->is($index + 1, self::AMPERSAND) ? $index + 2 : $index + 1;
        $name = $this->stream->is($next, T_STRING) ? $this->stream->tokens[$next]->text : null;
        $next = $name === null ? $next : $next + 1;
        if (! $this->stream->is($next, '(')) {
            return null;
        }
        $next = $this->stream->afterParentheses($next, self::READING);
        if ($this->stream->is($next, T_USE)) {
            $next = $this->stream->afterParentheses($next + 1, self::READING);
        }
        $next = $this->afterReturnType($next, ['{', ';']);

        if ($this->stream->is($next, ';')) {
            return null;
        }

        return ['kind' => 'function', 'keyword' => $index, 'open' => $next, 'close' => $this->stream->requireCloser($next, self::READING), 'name' => $name, 'arrow' => false];
    }

    /**
     * @return array{kind: 'function', keyword: int, open: int, close: int, name: null, arrow: true}
     */
    private function arrowAt(int $index): array
    {
        $next = $this->stream->is($index + 1, self::AMPERSAND) ? $index + 2 : $index + 1;
        $next = $this->afterReturnType($this->stream->afterParentheses($next, self::READING), [T_DOUBLE_ARROW]);
        if (! $this->stream->is($next, T_DOUBLE_ARROW)) {
            throw $this->stream->unexpected($next, self::READING);
        }

        return ['kind' => 'function', 'keyword' => $index, 'open' => $next, 'close' => $this->arrowEnd($next + 1), 'name' => null, 'arrow' => true];
    }

    /**
     * The last token of an arrow function's expression: the token before the first ';', ',',
     * closing bracket, `as`, closing tag, or ':' that no '?' inside the expression opened.
     * Brackets, closures and nested arrow functions inside it are skipped whole.
     */
    private function arrowEnd(int $index): int
    {
        $ternaries = 0;
        for (; $index < $this->stream->count(); $index++) {
            if ($this->stream->is($index, T_FN)) {
                $index = $this->arrowAt($index)['close'];
            } elseif ($this->stream->is($index, T_FUNCTION)) {
                $index = ($this->functionAt($index) ?? throw $this->stream->unexpected($index, self::READING))['close'];
            } elseif (($closer = $this->stream->closer($index)) !== null) {
                $index = $closer;
            } elseif ($this->stream->is($index, '?')) {
                $ternaries++;
            } elseif ($this->stream->is($index, ':') && $ternaries > 0) {
                $ternaries--;
            } elseif ($this->stream->is($index, [';', ',', ')', ']', '}', ':', T_AS, T_CLOSE_TAG])) {
                break;
            }
        }

        return $index - 1;
    }

    /**
     * @param  list<int|string>  $stops
     */
    private function afterReturnType(int $index, array $stops): int
    {
        if (! $this->stream->is($index, ':')) {
            return $index;
        }

        for ($index++; $index < $this->stream->count() && ! $this->stream->is($index, $stops); $index++) {
            $index = $this->stream->closer($index) ?? $index;
        }

        return $index;
    }
}
