import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, copyFileSync, existsSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { connect } from 'node:net';
import { basename, join } from 'node:path';
import { chromium } from 'playwright';

const job = JSON.parse(readFileSync(process.argv[2], 'utf8'));
const MAX_HEIGHT = 12000;
const sha256 = (value) => createHash('sha256').update(value).digest('hex');
const write = (record) => appendFileSync(job.results, JSON.stringify(record) + '\n');
const matchesPattern = (value, pattern) => new RegExp('^' + pattern.split('*').map((part) => part.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('.*') + '$').test(value ?? '');

let server = null;
let serverOutput = '';
const reachable = () => new Promise((resolve) => {
    const socket = connect(job.server.port, '127.0.0.1');
    socket.once('connect', () => { socket.destroy(); resolve(true); });
    socket.once('error', () => resolve(false));
});
const stopServer = async () => {
    if (server === null || server.exitCode !== null || server.signalCode !== null) {
        return;
    }
    const exited = new Promise((resolve) => server.once('exit', resolve));
    server.kill('SIGKILL');
    await exited;
};
const startServer = async () => {
    if (await reachable()) {
        throw new Error(`SCREEN_PORT_BUSY: Another program holds 127.0.0.1:${job.server.port}. Choose another range with --port.`);
    }
    serverOutput = '';
    const [command, ...args] = job.server.command;
    server = spawn(command, args, { cwd: job.server.cwd, env: job.server.env, stdio: ['ignore', 'ignore', 'pipe'] });
    server.stderr.on('data', (chunk) => { serverOutput = (serverOutput + chunk).slice(-2000); });
    for (let attempt = 0; attempt < 300 && server.exitCode === null; attempt++) {
        if (await reachable()) {
            return;
        }
        await new Promise((resolve) => setTimeout(resolve, 50));
    }
    throw new Error(`SCREEN_SERVER_FAILED: PHP could not serve the app. ${serverOutput.trim()}`);
};
for (const signal of ['SIGTERM', 'SIGINT']) {
    process.once(signal, async () => {
        await stopServer();
        process.exit(1);
    });
}

const restoreDatabase = () => {
    for (const suffix of ['-wal', '-shm', '-journal']) {
        rmSync(job.database.live + suffix, { force: true });
    }
    copyFileSync(job.database.snapshot, job.database.live);
    rmSync(job.request_numbers, { force: true, recursive: true });
};

const exclusionFor = (routeId) => {
    const route = job.routes[routeId];
    if (!route) {
        return 'The link does not match a GET route of this app.';
    }
    const rule = job.exclude.find((entry) => (entry.route && matchesPattern(routeId, entry.route)) || (entry.uri && matchesPattern(route.uri, entry.uri)));
    return rule ? rule.reason : null;
};

const variantOf = (routeId, url) => {
    const names = job.variants[routeId] ?? [];
    const query = new URL(url, job.base_url).searchParams;
    const chosen = names.filter((name) => query.get(name)).map((name) => `${name}=${query.get(name)}`);
    return chosen.length === 0 ? null : chosen.join('&');
};

const normalise = (html) => html
    .replace(/(<meta[^>]+name="csrf-token"[^>]+content=")[^"]*/g, '$1')
    .replace(/(<input[^>]+name="_token"[^>]+value=")[^"]*/g, '$1')
    .replace(/(data-csrf=")[^"]*/g, '$1')
    .replace(/ wire:(snapshot|effects|id|key)="[^"]*"/g, '')
    .replace(/ nonce="[^"]*"/g, '')
    .replace(/eyJpdiI6[A-Za-z0-9+/=]+/g, 'encrypted')
    .replaceAll(job.base_url, '')
    .replaceAll(encodeURIComponent(job.base_url), '');

const traceOf = (name) => {
    const file = join(job.request_numbers, 'traces', basename(name ?? ''));
    return name && existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : {};
};

let loading = new Set();

const settle = async (page) => {
    await page.evaluate(() => {
        document.querySelectorAll('img[loading="lazy"]').forEach((image) => { image.loading = 'eager'; });
    });
    const deadline = Date.now() + job.settle_ms;
    let previous = null;
    let steady = 0;
    while (Date.now() < deadline) {
        const state = await page.evaluate(() => {
            const images = Array.from(document.images).every((image) => image.complete);
            return `${document.readyState}:${document.fonts.status}:${images}:${document.documentElement.outerHTML.length}:${document.documentElement.scrollHeight}`;
        });
        steady = state === previous && state.startsWith('complete:loaded:true') && loading.size === 0 ? steady + 1 : 0;
        if (steady >= 3) {
            return true;
        }
        previous = state;
        await page.waitForTimeout(50);
    }
    return false;
};

const photograph = async (page) => {
    const size = await page.evaluate(() => ({ width: document.documentElement.clientWidth, height: Math.max(document.documentElement.scrollHeight, window.innerHeight) }));
    const height = Math.min(size.height, MAX_HEIGHT);
    const bytes = await page.screenshot({ fullPage: true, animations: 'disabled', caret: 'hide', scale: 'css', clip: { x: 0, y: 0, width: size.width, height } });
    const hash = sha256(bytes);
    const file = join(job.images, hash + '.png');
    if (!existsSync(file)) {
        const temporary = `${file}.${process.pid}.tmp`;
        writeFileSync(temporary, bytes);
        renameSync(temporary, file);
    }
    return { image_sha256: hash, width: bytes.readUInt32BE(16), height: bytes.readUInt32BE(20), truncated: size.height > MAX_HEIGHT };
};

const browser = await chromium.launch({
    args: ['--font-render-hinting=none', '--disable-lcd-text', '--force-color-profile=srgb', '--disable-partial-raster', '--disable-skia-runtime-opts', '--hide-scrollbars'],
});
const context = await browser.newContext({
    viewport: { width: job.viewport.width, height: job.viewport.height },
    deviceScaleFactor: 1,
    isMobile: job.viewport.width < 768,
    hasTouch: job.viewport.width < 768,
    locale: 'en-US',
    timezoneId: 'UTC',
    colorScheme: job.viewport.color_scheme ?? 'light',
    reducedMotion: 'reduce',
    serviceWorkers: 'block',
    acceptDownloads: false,
});
await context.clock.setFixedTime(new Date(job.clock));
await context.addInitScript(() => {
    let seed = 1;
    Math.random = () => {
        seed = (seed * 16807) % 2147483647;
        return (seed - 1) / 2147483646;
    };
});

let blocked = [];
let consoleErrors = [];
await context.route('**/*', (route) => {
    const url = route.request().url();
    if (url.startsWith(job.base_url + '/') || url.startsWith('data:') || url.startsWith('blob:')) {
        return route.continue();
    }
    blocked.push(url.split(/[?#]/)[0]);
    return route.abort('blockedbyclient');
});

const openPage = async () => {
    const page = await context.newPage();
    page.on('console', (message) => message.type() === 'error' && consoleErrors.push(message.text().replaceAll(job.base_url, '').slice(0, 500)));
    page.on('pageerror', (error) => consoleErrors.push(String(error.message).replaceAll(job.base_url, '').slice(0, 500)));
    page.on('dialog', (dialog) => dialog.dismiss());
    loading = new Set();
    page.on('request', (request) => ['fetch', 'xhr'].includes(request.resourceType()) && loading.add(request));
    page.on('requestfinished', (request) => loading.delete(request));
    page.on('requestfailed', (request) => loading.delete(request));
    return page;
};

const signIn = async () => {
    if (job.persona.user_id === null) {
        return;
    }
    const response = await context.request.get(`${job.base_url}/__molly/sign-in?guard=${encodeURIComponent(job.persona.guard)}&user=${encodeURIComponent(job.persona.user_id)}`);
    const body = response.ok() ? await response.json() : { signed_in: false };
    if (!body.signed_in) {
        throw new Error(`SCREEN_SIGN_IN_FAILED: persona ${job.persona.key} (user ${job.persona.user_id}) could not sign in, HTTP ${response.status()}.`);
    }
};

const perform = async (page, steps) => {
    for (const step of steps) {
        if (step.click) {
            await page.locator(step.click).first().click({ timeout: 3000 });
        } else if (step.fill) {
            await page.locator(step.fill).first().fill(String(step.value ?? ''), { timeout: 3000 });
        } else if (step.press) {
            await page.keyboard.press(step.press);
        }
        await settle(page);
    }
};

const visit = async (url, routeId, steps = []) => {
    restoreDatabase();
    blocked = [];
    consoleErrors = [];
    const page = await openPage();
    const result = { url, final_url: null, http_status: null, title: null, views: [], files: {}, tables: [], image_sha256: null, width: null, height: null, truncated: false, dom_sha256: null, outcome: 'failed', error: null, hrefs: [], landed: null };
    let timedOut = false;
    try {
        const response = await page.goto(job.base_url + url, { waitUntil: 'load', timeout: job.page_timeout_ms });
        const headers = response?.headers() ?? {};
        const final = new URL(page.url());
        result.final_url = final.origin === job.base_url ? final.pathname + final.search : final.href;
        result.http_status = response?.status() ?? null;
        result.landed = decodeURIComponent(headers['x-molly-route'] ?? '');
        const exception = decodeURIComponent(headers['x-molly-exception'] ?? '');
        result.views = (headers['x-molly-views'] ?? '').split(',').filter(Boolean).map(decodeURIComponent);
        Object.assign(result, traceOf(headers['x-molly-trace']));
        if (!(headers['content-type'] ?? '').startsWith('text/html')) {
            result.outcome = 'not_html';
            result.error = `The response is ${headers['content-type'] ?? 'without a content type'}.`;
        } else if (result.landed !== routeId) {
            result.outcome = 'redirects';
            result.hrefs = [result.final_url];
        } else {
            const settled = await settle(page);
            await perform(page, steps);
            result.title = await page.title();
            Object.assign(result, await photograph(page));
            const html = normalise(await page.content());
            result.dom_sha256 = sha256(html);
            result.hrefs = await page.evaluate(() => Array.from(document.querySelectorAll('a[href]'), (anchor) => anchor.href));
            result.outcome = result.http_status >= 400 ? 'failed' : 'captured';
            result.error = result.http_status >= 400 ? [`The app answered HTTP ${result.http_status}.`, exception].filter(Boolean).join(' ') : settled ? null : 'The page was still changing when it was captured.';
        }
    } catch (error) {
        const message = String(error.message).split('\n')[0].replaceAll(job.base_url, '');
        timedOut = message.includes('page.goto: Timeout');
        result.outcome = message.includes('Download is starting') ? 'not_html' : 'failed';
        result.error = message.includes('Download is starting') ? 'The route sends a file.' : message.slice(0, 500);
    } finally {
        await page.close().catch(() => {});
    }
    if (timedOut) {
        result.error = `The page did not answer within ${job.page_timeout_ms / 1000} seconds.`;
        await stopServer();
        await startServer();
    }
    result.console_errors = [...new Set(consoleErrors)].filter((message) => !message.includes('ERR_BLOCKED_BY_CLIENT'));
    result.failed_requests = [...new Set(blocked)].sort();
    return result;
};

const localPaths = (hrefs) => {
    const paths = [];
    for (const href of hrefs) {
        let url;
        try {
            url = new URL(href, job.base_url);
        } catch {
            continue;
        }
        if (url.origin === job.base_url && !url.pathname.startsWith('/__molly/')) {
            paths.push(url.pathname + url.search);
        }
    }
    return [...new Set(paths)];
};

const known = new Map();
const matchRoutes = async (paths) => {
    const missing = paths.filter((path) => !known.has(path));
    for (let start = 0; start < missing.length; start += 20) {
        const batch = missing.slice(start, start + 20);
        const response = await context.request.get(`${job.base_url}/__molly/match?urls=${encodeURIComponent(JSON.stringify(batch))}`);
        const body = response.ok() ? await response.json() : {};
        batch.forEach((path) => known.set(path, body[path] ?? null));
    }
    return paths.map((path) => ({ path, route: known.get(path) }));
};

const visited = new Map();
const queue = [];
const enqueue = async (paths, from) => {
    const edges = [];
    for (const { path, route } of await matchRoutes(paths)) {
        if (route === null || !job.routes[route]) {
            continue;
        }
        const variant = variantOf(route, path);
        const screen = variant === null ? route : `${route}?${variant}`;
        edges.push(screen);
        if (exclusionFor(route) !== null) {
            continue;
        }
        const seen = visited.get(screen) ?? 0;
        const limit = job.max_per_route;
        if (seen >= limit || queue.some((entry) => entry.screen === screen && entry.path === path)) {
            continue;
        }
        visited.set(screen, seen + 1);
        queue.push({ path, route, screen, from });
    }
    return [...new Set(edges)];
};

try {
    restoreDatabase();
    await startServer();
    await signIn();
    await enqueue(job.start, null);
    await enqueue(job.bound_urls, null);
    while (queue.length > 0) {
        const { path, route, screen } = queue.shift();
        const capture = await visit(path, route);
        capture.repeat = 'not_checked';
        if (job.repeat && capture.image_sha256 !== null) {
            const again = await visit(path, route);
            capture.repeat = again.image_sha256 === capture.image_sha256 ? 'identical' : 'different';
            capture.dom_sha256 = again.dom_sha256 === capture.dom_sha256 ? capture.dom_sha256 : null;
        }
        capture.links_to = (await enqueue(localPaths(capture.hrefs), screen)).filter((target) => target !== screen);
        delete capture.hrefs;
        write({ type: 'capture', screen, route, ...capture });
        for (const interaction of job.interactions.filter((entry) => entry.route === route && capture.outcome === 'captured' && screen === route)) {
            const opened = await visit(path, route, interaction.steps);
            delete opened.hrefs;
            write({ type: 'capture', screen: `${route}#${interaction.key}`, route, ...opened, repeat: 'not_checked', links_to: [] });
        }
    }
    write({ type: 'done', chromium: browser.version() });
} catch (error) {
    write({ type: 'stopped', error: String(error.message).split('\n')[0] });
    process.exitCode = 1;
} finally {
    await browser.close();
    await stopServer();
}
