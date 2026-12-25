# Phone components

Every component Molly draws on the web has a phone twin, or a sentence that says why it has none. A twin is a Blade partial of [NativePHP](https://nativephp.com) elements, such as `native:column` and `native:button`, with a PHP record that holds its data. Molly does not require NativePHP and does not run on a phone. A NativePHP app that installs Molly can include the partials.

Open `/molly/phone` to see each component beside its twin. The twin is a preview: Molly reads the native elements itself and draws them as HTML. It is close, but it is not a screenshot of a phone.

## The four parts

| Part | Where | What it does |
|---|---|---|
| Record | `src/Phone/<Group>/<Name>.php` | Holds plain data and works out the words, tones and buttons. |
| Partial | `resources/views/phone/<group>/<name>.blade.php` | Draws the record with native elements. |
| Story | `resources/phone/stories/<group>/<name>.php` | Lists the states the twin can show, with a web sample where one can be drawn. |
| Mapping row | `resources/phone/mapping/<group>.php` | Pairs the web component with its record, and says what the phone version changes or why there is no twin. |

Records are built from the ones in `src/Phone/Base`. `Styles` holds the shared classes. `ThemeTokens` reads the colors from `resources/css/tokens.css`, so the phone and the web cannot drift apart.

## Use a twin in an app

```blade
@php($chip = (new \Sifrious\Molly\Phone\Base\StateChip('ready'))->toArray())
@include($chip['partial'], $chip)
```

Pass `ThemeTokens::theme()` to the NativePHP theme so the color names exist. The screen that includes a partial supplies its methods: a link calls `open('/molly/runs/12')`, a field calls `set('note')`, and a button calls the method its label names, such as `start()`.

## Add a component

1. Add the web component. `tests/Feature/Phone/PhoneComponentsTest.php` fails and names it.
2. Write its record, partial and story, or decide that a phone has no use for it.
3. Add the mapping row. A row without a twin needs a reason.
4. Run `vendor/bin/pest tests/Feature/Phone`.

The tests check that every row has a twin or a reason, that each story uses only elements, attributes, classes and icons on the lists in `src/Phone/Elements.php` and `src/Phone/Classes.php`, and that each form field and action of a Blade component appears in its twin. For React components, no test compares the fields and actions.

## Limits

- The preview does not run SwiftUI or Jetpack Compose. Check a screen on a simulator before you rely on its spacing.
- A NativePHP select returns the option's text, not a key. The screen maps it back.
- The Bloom plugin's screens are native Mac views already. Their rows name the phone twin that shows the same thing.
