// Exercise the real Rust IPC and embedded frontend in a Windows WebView2 process.
// No page routes, Tauri globals, filesystem responses, or image data are mocked.
// CDP setup follows https://playwright.dev/docs/webview2 .
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFile, mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { chromium, expect } from '@playwright/test';

const repository = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const executable = resolve(repository, process.argv[2] ?? 'release/SimpleImageViewer.exe');
const reports = join(repository, 'target', 'portable-verification');
const completed = [];
const processLog = [];
const children = [];
let temporaryRoot;
let reportInitialized = false;
let browser;
let page;

async function unusedLocalPort() {
  const server = createServer();
  await new Promise((accept, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', accept);
  });
  const port = server.address().port;
  await new Promise((accept, reject) => server.close((error) => error ? reject(error) : accept()));
  return port;
}

async function checkNoExistingViewer() {
  const config = JSON.parse(await readFile(join(repository, 'src-tauri', 'tauri.conf.json'), 'utf8'));
  // The single-instance plugin uses this mutex even if the executable was renamed.
  // Pass the identifier as data rather than interpolating it into PowerShell code.
  const result = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `
    $ErrorActionPreference = 'Stop'
    try {
      $mutex = [Threading.Mutex]::OpenExisting($env:SIV_TEST_MUTEX_NAME)
      $mutex.Dispose()
      Write-Error 'Close the running Simple Image Viewer before its native interaction test.'
      exit 1
    } catch [Threading.WaitHandleCannotBeOpenedException] {
      exit 0
    }
  `], {
    env: { ...process.env, SIV_TEST_MUTEX_NAME: config.identifier + '-sim' },
    windowsHide: true,
    encoding: 'utf8',
    timeout: 10_000,
  });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, result.stderr || 'Could not verify that the viewer is closed.');
}

function startViewer(path, args, cwd, env) {
  const child = spawn(path, args, { cwd, env, shell: false, stdio: ['ignore', 'pipe', 'pipe'] });
  const record = { child, outcome: null, finished: null };
  record.finished = new Promise((accept) => {
    child.once('error', (error) => {
      record.outcome = { error: error.message };
      accept(record.outcome);
    });
    child.once('exit', (code, signal) => {
      record.outcome = { code, signal };
      accept(record.outcome);
    });
  });
  for (const stream of [child.stdout, child.stderr]) {
    stream.setEncoding('utf8');
    stream.on('data', (data) => {
      processLog.push(data);
      if (processLog.length > 100) processLog.shift();
    });
  }
  children.push(record);
  return record;
}

function ensureRunning(record) {
  assert.equal(record.outcome, null,
    `Viewer exited before completing the test: ${JSON.stringify(record.outcome)}. Check WebView2 Runtime installation.`);
}

async function waitForDebugger(endpoint, process) {
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    ensureRunning(process);
    try {
      const response = await fetch(`${endpoint}/json/version`, { signal: AbortSignal.timeout(1_000) });
      if (response.ok && (await response.json()).webSocketDebuggerUrl) return;
    } catch {
      // Startup can take several seconds on a fresh Windows runner/profile.
    }
    await delay(150);
  }
  throw new Error('The launched WebView2 did not expose its local CDP endpoint within 60 seconds.');
}

async function findViewerPage(process) {
  const deadline = Date.now() + 15_000;
  while (Date.now() < deadline) {
    ensureRunning(process);
    for (const context of browser.contexts()) {
      for (const candidate of context.pages()) {
        if (await candidate.locator('#viewport').count().catch(() => 0)) return candidate;
      }
    }
    await delay(100);
  }
  throw new Error('No embedded image viewer page appeared in the launched WebView2.');
}

async function displayed(filename, counter) {
  await expect(page.locator('#file-name')).toHaveText(filename, { timeout: 15_000 });
  await expect(page.locator('#counter')).toHaveText(counter);
  await expect(page.locator('#image-layer img')).toBeVisible({ timeout: 15_000 });
  await expect(page.locator('#image-layer img')).toHaveJSProperty('naturalWidth', 64);
  await expect(page.locator('#image-layer img')).toHaveJSProperty('naturalHeight', 64);
  await expect(page.locator('#image-layer img')).toHaveAttribute('src', /^blob:/);
  await expect(page.locator('#error')).toBeHidden();
  await expect(page.locator('#loading')).toBeHidden();
  await expect(page).toHaveTitle(`${filename} — Simple Image Viewer`);
}

async function geometry() {
  return page.locator('#image-layer img').evaluate((image) => {
    const bounds = image.getBoundingClientRect();
    const matrix = new DOMMatrix(getComputedStyle(image).transform);
    return { left: bounds.left, top: bounds.top, width: bounds.width, height: bounds.height, scale: matrix.a };
  });
}

function near(actual, expected, message, tolerance = 0.15) {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${message}: expected ${expected}, got ${actual}`);
}

function passed(description) {
  completed.push(description);
  console.log(`PASS: ${description}`);
}

async function forwarded(path, args, cwd, env) {
  const second = startViewer(path, args, cwd, env);
  const deadline = Date.now() + 15_000;
  while (second.outcome === null && Date.now() < deadline) await delay(100);
  assert.notEqual(second.outcome, null, 'A second instance did not forward its filename and exit.');
  assert.equal(second.outcome.code, 0, `Second instance failed: ${JSON.stringify(second.outcome)}`);
}

async function run() {
  if (process.platform !== 'win32') throw new Error('The native WebView2 interaction test requires Windows; it cannot run in a browser preview.');
  await mkdir(reports, { recursive: true });
  await writeFile(join(reports, 'native-webview.json'), JSON.stringify({
    status: 'running', testedAt: new Date().toISOString(), executable,
  }, null, 2) + '\n');
  reportInitialized = true;
  await checkNoExistingViewer();
  const executableBytes = await readFile(executable);
  const sha256 = createHash('sha256').update(executableBytes).digest('hex');
  temporaryRoot = await mkdtemp(join(tmpdir(), 'Simple Image Viewer native '));
  const binaryDirectory = join(temporaryRoot, 'standalone binary');
  const imagesDirectory = join(temporaryRoot, '한글 images');
  const nestedDirectory = join(imagesDirectory, 'nested');
  const outsideDirectory = join(temporaryRoot, 'another folder');
  await Promise.all([binaryDirectory, nestedDirectory, outsideDirectory].map((path) => mkdir(path, { recursive: true })));
  const isolatedExecutable = join(binaryDirectory, 'SimpleImageViewer.exe');
  const fixture = join(repository, 'src-tauri', 'icons', 'icon.png');
  const photo2 = join(imagesDirectory, 'photo2.png');
  const photo10 = join(imagesDirectory, 'photo10.png');
  const damaged = join(imagesDirectory, 'damaged.png');
  const outsideName = '외부 사진.png';
  await Promise.all([
    copyFile(executable, isolatedExecutable),
    copyFile(fixture, photo2),
    copyFile(fixture, photo10),
    copyFile(fixture, join(nestedDirectory, 'hidden.png')),
    copyFile(fixture, join(outsideDirectory, outsideName)),
    writeFile(join(imagesDirectory, 'notes.txt'), 'Non-image files must not enter the gallery.'),
  ]);
  assert.deepEqual(await readdir(binaryDirectory), ['SimpleImageViewer.exe']);
  const port = await unusedLocalPort();
  const endpoint = `http://127.0.0.1:${port}`;
  // These settings apply only to this child, never to the installed app or registry.
  const env = {
    ...process.env,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-debugging-address=127.0.0.1`,
    WEBVIEW2_USER_DATA_FOLDER: join(temporaryRoot, 'webview-profile'),
  };
  const first = startViewer(isolatedExecutable, [photo2], temporaryRoot, env);
  await waitForDebugger(endpoint, first);
  browser = await chromium.connectOverCDP(endpoint, { timeout: 15_000 });
  page = await findViewerPage(first);
  page.setDefaultTimeout(10_000);
  const pageErrors = [];
  page.on('pageerror', (error) => pageErrors.push(error.message));
  await page.bringToFront();
  assert.equal(await page.evaluate(() => typeof window.__TAURI_INTERNALS__?.invoke), 'function',
    'The page must have the real Tauri IPC runtime.');
  await displayed('photo2.png', '1 / 2');
  await expect(page.locator('#previous')).toBeDisabled();
  passed('One isolated EXE opens a real PNG through Rust IPC; Unicode folder, natural ordering, and subdirectory exclusion are correct.');

  await page.locator('#viewport').focus();
  await page.keyboard.press('ArrowRight');
  await displayed('photo10.png', '2 / 2');
  await expect(page.locator('#next')).toBeDisabled();
  await page.keyboard.press('ArrowRight');
  await displayed('photo10.png', '2 / 2');
  await page.keyboard.press('ArrowLeft');
  await displayed('photo2.png', '1 / 2');
  await page.keyboard.press('ArrowUp');
  await displayed('photo2.png', '1 / 2');
  await page.keyboard.press('ArrowDown');
  await displayed('photo10.png', '2 / 2');
  await page.keyboard.press('ArrowUp');
  await displayed('photo2.png', '1 / 2');
  passed('All four arrow keys navigate the native gallery and clamp at both folder boundaries.');

  const viewport = await page.locator('#viewport').boundingBox();
  assert.ok(viewport, 'The viewport has no onscreen bounds.');
  const pointer = { x: viewport.x + viewport.width / 2 + 16, y: viewport.y + viewport.height / 2 + 12 };
  await page.mouse.move(pointer.x, pointer.y);
  const beforeWheel = await geometry();
  const anchoredPixel = {
    x: (pointer.x - beforeWheel.left) / beforeWheel.scale,
    y: (pointer.y - beforeWheel.top) / beforeWheel.scale,
  };
  await page.mouse.wheel(0, -120);
  await expect.poll(async () => (await geometry()).scale).toBeGreaterThan(beforeWheel.scale);
  const afterWheel = await geometry();
  near((pointer.x - afterWheel.left) / afterWheel.scale, anchoredPixel.x, 'Wheel zoom preserves the horizontal image pixel under the pointer');
  near((pointer.y - afterWheel.top) / afterWheel.scale, anchoredPixel.y, 'Wheel zoom preserves the vertical image pixel under the pointer');
  await expect(page.locator('#zoom')).not.toHaveText('100%');
  await expect(page.locator('#fit')).toHaveAttribute('aria-pressed', 'false');
  await page.screenshot({ path: join(reports, 'native-wheel.png') });
  await page.mouse.wheel(0, 120);
  await expect.poll(async () => (await geometry()).scale).toBeLessThan(afterWheel.scale);
  near((await geometry()).scale, beforeWheel.scale, 'The reverse wheel returns to the original scale', 0.002);
  passed('Real WebView2 wheel events zoom in and out while anchoring the image pixel under the cursor.');

  const beforeDrag = await geometry();
  await page.mouse.move(pointer.x, pointer.y);
  await page.mouse.down();
  await page.mouse.move(pointer.x + 77, pointer.y + 43, { steps: 5 });
  await page.mouse.up();
  const afterDrag = await geometry();
  near(afterDrag.left - beforeDrag.left, 77, 'Dragging changes horizontal image position', 1);
  near(afterDrag.top - beforeDrag.top, 43, 'Dragging changes vertical image position', 1);
  await expect(page.locator('#viewport')).not.toHaveClass(/dragging/);
  await page.locator('#fit').click();
  const fitted = await geometry();
  near(fitted.left + fitted.width / 2, viewport.x + viewport.width / 2, 'Fit recenters horizontally', 1);
  near(fitted.top + fitted.height / 2, viewport.y + viewport.height / 2, 'Fit recenters vertically', 1);
  await expect(page.locator('#fit')).toHaveAttribute('aria-pressed', 'true');
  await page.mouse.move(pointer.x, pointer.y);
  await page.mouse.wheel(0, -120);
  await expect.poll(async () => (await geometry()).scale).toBeGreaterThan(1);
  await page.locator('#actual').click();
  near((await geometry()).scale, 1, '100% restores actual pixel size', 0.002);
  await expect(page.locator('#actual')).toHaveAttribute('aria-pressed', 'true');
  await page.keyboard.press('0');
  await expect(page.locator('#fit')).toHaveAttribute('aria-pressed', 'true');
  passed('Pointer dragging, fit-to-window, and actual-size controls update the native image transform.');

  // A newly added third file is discovered by reopening the same folder through
  // a real second process. Natural order is damaged.png, photo2.png, photo10.png.
  await writeFile(damaged, 'Intentionally damaged PNG fixture.');
  await forwarded(isolatedExecutable, [photo2], temporaryRoot, env);
  await displayed('photo2.png', '2 / 3');
  await page.keyboard.press('ArrowLeft');
  await expect(page.locator('#file-name')).toHaveText('damaged.png');
  await expect(page.locator('#counter')).toHaveText('1 / 3');
  await expect(page.locator('#error')).toBeVisible();
  await expect(page.locator('#error-message')).not.toBeEmpty();
  await expect(page.locator('#image-layer img')).toHaveCount(0);
  await page.screenshot({ path: join(reports, 'native-corrupt-image.png') });
  await page.keyboard.press('ArrowRight');
  await displayed('photo2.png', '2 / 3');
  await page.keyboard.press('ArrowLeft');
  await expect(page.locator('#error')).toBeVisible();
  await copyFile(fixture, damaged);
  await page.locator('#retry').click();
  await displayed('damaged.png', '1 / 3');
  passed('A corrupt image reports a real decoder error; navigation recovers and Retry opens the repaired file.');

  await forwarded(isolatedExecutable, [outsideName], outsideDirectory, env);
  await displayed(outsideName, '1 / 1');
  await expect(page.locator('#previous')).toBeDisabled();
  await expect(page.locator('#next')).toBeDisabled();
  await expect(page.locator('#folder-name')).toContainText('another folder');
  assert.equal(browser.contexts().flatMap((context) => context.pages()).length, 1,
    'A second file launch must reuse the existing WebView rather than opening another page.');
  ensureRunning(first);
  assert.deepEqual(pageErrors, [], 'The embedded frontend emitted uncaught JavaScript errors.');
  passed('A second process resolves a relative Unicode filename using its own folder and reuses the existing viewer.');
  await page.screenshot({ path: join(reports, 'native-complete.png') });
  await writeFile(join(reports, 'native-webview.json'), JSON.stringify({
    status: 'passed',
    testedAt: new Date().toISOString(),
    executable,
    sha256,
    browserVersion: browser.version(),
    checks: completed,
  }, null, 2) + '\n');
}

async function cleanup() {
  // Kill only processes this script started. Never kill by executable name.
  // Terminate the app tree before disconnecting CDP, so its WebView descendants
  // cannot outlive the root process and retain the temporary profile lock.
  for (const record of children.toReversed()) {
    if (record.child.pid && record.outcome === null) {
      const result = spawnSync('taskkill.exe', ['/PID', String(record.child.pid), '/T', '/F'], {
        windowsHide: true, encoding: 'utf8', timeout: 10_000,
      });
      if (result.error) processLog.push(`Cleanup error: ${result.error.message}`);
      await Promise.race([record.finished, delay(5_000, undefined, { ref: false })]);
    }
  }
  if (browser) await browser.close().catch(() => {});
  if (temporaryRoot) await rm(temporaryRoot, { recursive: true, force: true, maxRetries: 15, retryDelay: 200 });
}

try {
  await run();
} catch (error) {
  console.error(error);
  process.exitCode = 1;
  if (reportInitialized) {
    if (page && !page.isClosed()) {
      await page.screenshot({ path: join(reports, 'native-failure.png'), timeout: 5_000 }).catch(() => {});
    }
    await writeFile(join(reports, 'native-webview.json'), JSON.stringify({
      status: 'failed', testedAt: new Date().toISOString(), executable,
      checksCompleted: completed, error: String(error), processLog: processLog.join('').slice(-16_000),
    }, null, 2) + '\n');
  }
} finally {
  try {
    await cleanup();
  } catch (error) {
    console.error('Native test cleanup failed:', error);
    process.exitCode = 1;
    if (reportInitialized) {
      await writeFile(join(reports, 'native-webview.json'), JSON.stringify({
        status: 'failed', testedAt: new Date().toISOString(), executable,
        checksCompleted: completed, cleanupError: String(error),
      }, null, 2) + '\n');
    }
  }
}
