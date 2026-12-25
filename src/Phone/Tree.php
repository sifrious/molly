<?php

namespace Sifrious\Molly\Phone;

use DOMDocument;
use DOMElement;
use DOMText;

final class Tree
{
    private const string ATTRIBUTE = '/(?<name>[:@]?[A-Za-z][A-Za-z0-9:._-]*)(?:\s*=\s*(?:"(?<double>(?:\{\{.*?\}\}|[^"])*)"|\'(?<single>[^\']*)\'))?/s';

    private const string TAG = '/<(?<close>\/?)native:(?<tag>[a-z-]+)(?<attributes>(?:"(?:\{\{.*?\}\}|[^"])*"|\'[^\']*\'|[^>"\'])*?)(?<self>\/?)>/s';

    public static function compile(string $blade): string
    {
        return preg_replace_callback(self::TAG, fn (array $match) => $match['close'] === '/'
            ? '</node>'
            : '<?php echo \\'.self::class.'::open('.var_export($match['tag'], true).', ['.self::attributes($match['attributes']).'], '.($match['self'] === '/' ? 'true' : 'false').'); ?>', $blade);
    }

    public static function open(string $tag, array $attributes, bool $closed): string
    {
        return '<node tag="'.$tag.'" with="'.htmlspecialchars(json_encode($attributes, JSON_THROW_ON_ERROR | JSON_INVALID_UTF8_SUBSTITUTE), ENT_QUOTES | ENT_XML1).'"'.($closed ? '/>' : '>');
    }

    public static function parse(string $markup): array
    {
        $markup = preg_replace('/[^\x{9}\x{A}\x{D}\x{20}-\x{D7FF}\x{E000}-\x{FFFD}\x{10000}-\x{10FFFF}]/u', '', $markup);
        $document = new DOMDocument;
        $previous = libxml_use_internal_errors(true);
        $loaded = $document->loadXML('<?xml version="1.0" encoding="UTF-8"?><nodes>'.$markup.'</nodes>', LIBXML_PARSEHUGE);
        $errors = libxml_get_errors();
        libxml_clear_errors();
        libxml_use_internal_errors($previous);
        if (! $loaded) {
            throw new UnreadableTwin('The partial is not a tree of native elements: '.trim($errors[0]->message ?? 'unknown error'));
        }

        return self::children($document->documentElement);
    }

    public static function walk(array $nodes): array
    {
        $found = [];
        foreach ($nodes as $node) {
            if (is_array($node)) {
                $found = [...$found, $node, ...self::walk($node['children'])];
            }
        }

        return $found;
    }

    public static function text(array $nodes): string
    {
        $parts = [];
        foreach ($nodes as $node) {
            $parts[] = is_string($node)
                ? $node
                : implode(' ', array_filter([...array_map(fn (string $name) => is_scalar($node['attributes'][$name] ?? null) ? (string) $node['attributes'][$name] : '', ['label', 'title', 'placeholder', 'supporting', 'a11y-label']), self::text($node['children'])], fn (string $part) => $part !== ''));
        }

        return trim(preg_replace('/\s+/', ' ', implode(' ', $parts)));
    }

    private static function children(DOMElement $element): array
    {
        $children = [];
        foreach ($element->childNodes as $child) {
            if ($child instanceof DOMText) {
                trim($child->data) === '' || $children[] = $child->data;
            } elseif ($child instanceof DOMElement) {
                if ($child->nodeName !== 'node') {
                    throw new UnreadableTwin("The partial holds <{$child->nodeName}>, which is not a native element.");
                }
                $children[] = [
                    'tag' => $child->getAttribute('tag'),
                    'attributes' => json_decode($child->getAttribute('with'), true, 512, JSON_THROW_ON_ERROR),
                    'children' => self::children($child),
                ];
            }
        }

        return $children;
    }

    private static function attributes(string $source): string
    {
        preg_match_all(self::ATTRIBUTE, $source, $matches, PREG_SET_ORDER | PREG_UNMATCHED_AS_NULL);
        $compiled = [];
        foreach ($matches as $match) {
            $value = $match['double'] ?? $match['single'];
            $name = $match['name'];
            $name = $name === 'native:key' ? 'key' : $name;
            $compiled[] = str_starts_with($name, ':')
                ? var_export(substr($name, 1), true).' => ('.$value.')'
                : var_export($name, true).' => '.($value === null ? 'true' : self::value($value));
        }

        return implode(', ', $compiled);
    }

    private static function value(string $value): string
    {
        $parts = preg_split('/(\{\{.*?\}\})/s', $value, -1, PREG_SPLIT_DELIM_CAPTURE | PREG_SPLIT_NO_EMPTY);

        return $parts === [] ? "''" : implode('.', array_map(fn (string $part) => str_starts_with($part, '{{') ? '('.trim(substr($part, 2, -2)).')' : var_export($part, true), $parts));
    }
}
