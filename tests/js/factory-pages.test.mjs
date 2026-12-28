import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { LiveStatus } from '../../resources/js/factory.jsx';

/*
 * The markup of the Factory pages, rendered on the server side of React with the JSX transform of
 * the build. Run with node --import ./tests/js/jsx.mjs.
 */

const render = (component, props) => renderToStaticMarkup(createElement(component, props));
const announced = (html) => [...html.matchAll(/<p role="status"[^>]*>(.*?)<\/p>/g)].map((match) => match[1].replace(/<[^>]+>/g, ''));

test('announces the state of the connection and keeps the times out of the announcement', () => {
    const at = Date.UTC(2026, 11, 20, 12, 0, 0);
    for (const status of ['live', 'stale', 'disconnected', 'paused', 'offline', 'reload', 'gone']) {
        const html = render(LiveStatus, { connection: { status, failures: 1, lastOk: at, nextAt: at + 10000, reason: null }, refresh: () => {} });
        const said = announced(html);

        assert.equal(said.length, 1, status);
        assert.ok(said[0].length > 10, status);
        assert.ok(! /\d{2}:\d{2}/.test(said[0]), `${status} announces no time`);
        assert.match(html, /Last answer at <time/);
        assert.equal(html.includes('Next attempt at'), status === 'disconnected', status);
        assert.equal(html.includes('Reload the page'), status === 'reload', status);
    }
});

test('says the board may be out of date in words, not only with a colour', () => {
    const html = render(LiveStatus, { connection: { status: 'disconnected', failures: 2, lastOk: 0, nextAt: 20000, reason: 'network' }, refresh: () => {} });

    assert.match(announced(html)[0], /Disconnected from Molly\. What you see is what was read last\. Molly keeps working without this page\./);
    assert.match(html, /class="factory-live-dot" aria-hidden="true"/);
});
