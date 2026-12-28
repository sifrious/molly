/*
 * Lets node --test import the page components: a .jsx file is compiled with the JSX transform
 * Vite uses for the build, and an import without an extension finds its .js or .jsx file, as
 * Vite finds it.
 */
import { readFile } from 'node:fs/promises';
import { transformWithOxc } from 'vite';

export async function resolve(specifier, context, next) {
    try {
        return await next(specifier, context);
    } catch (error) {
        if (! specifier.startsWith('.') || /\.\w+$/.test(specifier)) {
            throw error;
        }
        for (const extension of ['.js', '.jsx']) {
            try {
                return await next(specifier + extension, context);
            } catch {
                // Try the next extension.
            }
        }
        throw error;
    }
}

export async function load(url, context, next) {
    if (! url.endsWith('.jsx')) {
        return next(url, context);
    }
    const path = new URL(url).pathname;
    const compiled = await transformWithOxc(await readFile(path, 'utf8'), path, { lang: 'jsx', jsx: { runtime: 'automatic' } });

    return { format: 'module', source: compiled.code, shortCircuit: true };
}
