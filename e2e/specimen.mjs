// Pictures of the specimen page, one per theme, for a person to look at.
//
// The specimen page shows every shared part and every token
// (client/src/specimen, docs/design/identity.md section 10.3). It exists in a
// development build only, so this starts the client's dev server, opens the
// page once per theme and saves a full-length screenshot of each.
//
//   node e2e/specimen.mjs DIR             save DIR/specimen-<theme>.png
//   node e2e/specimen.mjs DIR --phone     at phone width
//
// Needs Playwright with Chromium and the client's packages (pnpm --dir client install).
// Nothing is compared: fonts differ between machines. Attach the pictures to
// a change that touches styles.

import { spawn } from 'node:child_process';
import { mkdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const out = process.argv[2] && !process.argv[2].startsWith('--') ? resolve(process.argv[2]) : null;
if (!out) {
  console.error('usage: node e2e/specimen.mjs DIR [--phone]');
  process.exit(2);
}
mkdirSync(out, { recursive: true });
const width = process.argv.includes('--phone') ? 400 : 1100;

// The themes are the blocks of themes.css; a block without a name is the one
// the system setting picks, shown once dark and once light.
const css = readFileSync(join(root, 'client/src/theme/themes.css'), 'utf8');
const ids = [...new Set([...css.matchAll(/data-theme=['"]([\w-]+)['"]/g)].map((m) => m[1]))];
const looks = ids.length
  ? ids.map((id) => ({ name: id, theme: id, colorScheme: 'dark' }))
  : ['dark', 'light'].map((colorScheme) => ({ name: colorScheme, theme: null, colorScheme }));

const port = 20000 + Math.floor(Math.random() * 20000);
const dev = spawn('pnpm', ['--dir', join(root, 'client'), 'exec', 'vite', '--port', String(port), '--strictPort'], {
  stdio: ['ignore', 'pipe', 'pipe'],
});
let log = '';
dev.stdout.on('data', (d) => (log += d));
dev.stderr.on('data', (d) => (log += d));

async function up() {
  const start = Date.now();
  for (;;) {
    try {
      if ((await fetch(`http://localhost:${port}/`)).ok) return;
    } catch {
      // not listening yet
    }
    if (dev.exitCode !== null || Date.now() - start > 30000) throw new Error(`The dev server did not start.\n${log}`);
    await new Promise((r) => setTimeout(r, 200));
  }
}

let browser;
try {
  await up();
  browser = await chromium.launch();
  for (const look of looks) {
    const context = await browser.newContext({
      viewport: { width, height: 900 },
      colorScheme: look.colorScheme,
      deviceScaleFactor: 2,
    });
    const page = await context.newPage();
    page.on('pageerror', (e) => {
      throw new Error(`page error: ${e.message}`);
    });
    await page.goto(`http://localhost:${port}/#specimen${look.theme ? `=${look.theme}` : ''}`);
    const specimen = page.getByTestId('specimen');
    await specimen.waitFor();
    // The page scrolls inside itself; make the window as tall as what it holds.
    const height = await specimen.evaluate((el) => el.scrollHeight);
    await page.setViewportSize({ width, height: Math.ceil(height) });
    const file = join(out, `specimen-${look.name}.png`);
    await page.screenshot({ path: file });
    console.log(`  ${file}`);
    await context.close();
  }
} finally {
  await browser?.close();
  dev.kill();
}
