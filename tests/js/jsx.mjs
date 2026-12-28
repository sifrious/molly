// node --import ./tests/js/jsx.mjs --test 'tests/js/*.test.mjs'
import { register } from 'node:module';

register('./jsx-loader.mjs', import.meta.url);
