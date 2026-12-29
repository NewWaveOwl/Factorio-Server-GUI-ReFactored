// Optional local benchmark. Serve only static assets and the sanitized fixture.
const {chromium} = require('playwright-core');
const path = require('node:path');
const servers = require('./contracts/play-servers.json');

async function run(browser) {
    const samples = [];
    for (let i = 0; i < 30; ++i) {
        const context = await browser.newContext({serviceWorkers: 'block'});
        const page = await context.newPage();
        await page.route('**/*', route => {
            const url = new URL(route.request().url());
            if (url.origin !== 'http://lab.invalid' || route.request().method() !== 'GET') return route.abort();
            switch (url.pathname) {
            case '/api/play/session':
                return route.fulfill({json: {admin: true, can_play: true, vpn: {addresses: [], up: false}}});
            case '/api/play/servers':
                return route.fulfill({json: {servers, memory_supported: false}});
            case '/play.html':
            case '/play.js':
            case '/play.css':
                return route.fulfill({path: path.join(process.argv[2], url.pathname.slice(1))});
            default:
                return route.abort();
            }
        });
        await page.goto('http://lab.invalid/play.html');
        await page.waitForFunction(() => document.querySelectorAll('nav button').length === 2,
            undefined, {timeout: 6000});
        samples.push(await page.evaluate(() => performance.now()));
        await context.close();
    }
    samples.sort((a,b) => a-b);
    console.log(browser.version(), 'n=30 p50 (ms)', samples[14], 'p95 (ms)', samples[28]);
}

(async () => {
    const browser = await chromium.launch({channel: 'msedge', headless: true});
    try { await run(browser); } finally { await browser.close(); }
})();
