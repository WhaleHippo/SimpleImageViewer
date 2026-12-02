import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";

const folder = "C:\\사진 모음";
const first = `${folder}\\사진 1.jpg`;
const second = `${folder}\\사진 2.png`;
const last = `${folder}\\사진 10.webp`;
const outside = "C:\\다른 폴더\\새 이미지.png";

interface MockOptions {
  launch?: string | null;
  holdLaunch?: boolean;
  holdReads?: string[];
}

async function mockNative(page: Page, options: MockOptions = {}): Promise<void> {
  await page.addInitScript(({ options, folder, first, outside }) => {
    const callbacks = new Map<number, (value: unknown) => void>();
    const listeners = new Map<string, number[]>();
    let nextCallback = 0;
    let activeReads = 0;
    let releaseLaunch = () => {};
    const readGates = new Map<string, () => void>();
    const state = {
      readCalls: [] as string[],
      maxActiveReads: 0,
      titles: [] as string[],
      revokedUrls: [] as string[],
      launchReturned: false,
      fullscreen: false,
      dialogPath: null as string | null,
    };
    const emit = (event: string, payload: unknown) => {
      for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload });
    };
    const wait = (delay: number) => new Promise((resolve) => setTimeout(resolve, delay));
    const revoke = URL.revokeObjectURL.bind(URL);
    URL.revokeObjectURL = (url) => { state.revokedUrls.push(url); revoke(url); };

    Object.assign(window, {
      isTauri: true,
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
        transformCallback: (callback: (value: unknown) => void) => { const id = ++nextCallback; callbacks.set(id, callback); return id; },
        invoke: async (command: string, args: Record<string, any> = {}) => {
          if (command === "plugin:event|listen") {
            listeners.set(args.event, [...(listeners.get(args.event) ?? []), args.handler]);
            return args.handler;
          }
          if (command === "get_launch_path") {
            if (options.holdLaunch) await new Promise<void>((resolve) => { releaseLaunch = resolve; });
            state.launchReturned = true;
            return options.launch === undefined ? first : options.launch;
          }
          if (command === "supported_extensions") return ["jpg", "jpeg", "png", "webp", "gif", "bmp", "tiff"];
          if (command === "open_path") {
            const names = args.path === outside ? ["새 이미지.png"] : ["사진 1.jpg", "사진 2.png", "손상된 사진.png", "사진 10.webp"];
            const directory = args.path === outside ? "C:\\다른 폴더" : folder;
            const files = names.map((name) => ({ name, path: `${directory}\\${name}` }));
            return { directory, files, index: Math.max(0, files.findIndex((entry) => entry.path === args.path)) };
          }
          if (command === "read_image") {
            state.readCalls.push(args.path);
            activeReads++;
            state.maxActiveReads = Math.max(state.maxActiveReads, activeReads);
            try {
              if (options.holdReads?.includes(args.path)) await new Promise<void>((resolve) => readGates.set(args.path, resolve));
              await wait(0);
              if (args.path.includes("손상된")) throw new Error("손상된 이미지 파일입니다.");
              const canvas = document.createElement("canvas");
              canvas.width = 1200;
              canvas.height = 800;
              const context = canvas.getContext("2d")!;
              const gradient = context.createLinearGradient(0, 0, 1200, 800);
              gradient.addColorStop(0, "#658da9"); gradient.addColorStop(1, "#d2a27e");
              context.fillStyle = gradient; context.fillRect(0, 0, 1200, 800);
              context.fillStyle = "#29475c"; context.beginPath(); context.moveTo(0, 700); context.lineTo(340, 200); context.lineTo(720, 800); context.fill();
              context.fillStyle = "#c9e0ea"; context.beginPath(); context.arc(910, 170, 55, 0, Math.PI * 2); context.fill();
              const blob = await new Promise<Blob>((resolve) => canvas.toBlob((value) => resolve(value!), "image/png"));
              return await blob.arrayBuffer();
            } finally { activeReads--; }
          }
          if (command === "plugin:window|set_title") { state.titles.push(args.title); return; }
          if (command === "plugin:window|is_fullscreen") return state.fullscreen;
          if (command === "plugin:window|set_fullscreen") { state.fullscreen = args.value; return; }
          if (command === "plugin:dialog|open") return state.dialogPath;
          throw new Error(`Unexpected mock IPC: ${command}`);
        },
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
      __viewerTest: {
        state, emit,
        hasListener: (event: string) => listeners.has(event),
        releaseLaunch: () => releaseLaunch(),
        releaseRead: (path: string) => readGates.get(path)?.(),
      },
    });
  }, { options, folder, first, outside });
}

async function emit(page: Page, event: string, payload: unknown): Promise<void> {
  await page.evaluate(({ event, payload }) => (window as any).__viewerTest.emit(event, payload), { event, payload });
}

test("plain browser explains that native file access needs the desktop app", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByText("브라우저에서는 화면 미리보기만 가능합니다.", { exact: false })).toBeVisible();
  await expect(page.locator("#open")).toBeDisabled();
  await page.screenshot({ path: "test-results/empty-view.png" });
  await page.locator("#help").click();
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("launch displays a real PNG, zoom preserves cursor point, pan and fit work", async ({ page }) => {
  await mockNative(page);
  await page.goto("/");
  const image = page.locator("#image-layer img");
  await expect(image).toBeVisible();
  await expect(page.locator("#dimensions")).toHaveText("1,200 × 800");
  await expect(page).toHaveTitle("사진 1.jpg — Simple Image Viewer");
  const before = (await image.boundingBox())!;
  const pointer = { x: Math.round(before.x + before.width * 0.7), y: Math.round(before.y + before.height * 0.4) };
  await page.mouse.move(pointer.x, pointer.y);
  await page.mouse.wheel(0, -120);
  await expect.poll(async () => (await image.boundingBox())!.width).toBeGreaterThan(before.width);
  const after = (await image.boundingBox())!;
  expect((pointer.x - after.x) / after.width).toBeCloseTo((pointer.x - before.x) / before.width, 4);
  expect((pointer.y - after.y) / after.height).toBeCloseTo((pointer.y - before.y) / before.height, 4);
  await page.mouse.down();
  await page.mouse.move(pointer.x + 70, pointer.y + 25);
  await page.mouse.up();
  const dragged = (await image.boundingBox())!;
  expect(dragged.x - after.x).toBeCloseTo(70, 2);
  expect(dragged.y - after.y).toBeCloseTo(25, 2);
  await page.keyboard.press("1");
  await expect(page.locator("#zoom")).toHaveText("100%");
  await page.keyboard.press("0");
  await expect.poll(async () => (await image.boundingBox())!.width).toBeCloseTo(before.width, 1);
  await page.screenshot({ path: "test-results/image-view.png" });
});

test("arrow navigation clamps to folder and recovers past a corrupt image", async ({ page }) => {
  await mockNative(page);
  await page.goto("/");
  await expect(page.locator("#image-layer img")).toBeVisible();
  await page.keyboard.press("ArrowLeft");
  await expect(page.locator("#counter")).toHaveText("1 / 4");
  await expect(page.locator("#previous")).toBeDisabled();
  await page.keyboard.press("ArrowRight");
  await expect(page).toHaveTitle("사진 2.png — Simple Image Viewer");
  await page.keyboard.press("ArrowDown");
  await expect(page.locator("#error-message")).toHaveText("손상된 이미지 파일입니다.");
  await expect(page.locator("#counter")).toHaveText("3 / 4");
  await page.keyboard.press("ArrowRight");
  await expect(page).toHaveTitle("사진 10.webp — Simple Image Viewer");
  await expect(page.locator("#error")).toBeHidden();
  await page.keyboard.press("ArrowRight");
  await expect(page.locator("#counter")).toHaveText("4 / 4");
  await expect(page.locator("#next")).toBeDisabled();
  await page.keyboard.press("ArrowUp");
  await expect(page.locator("#counter")).toHaveText("3 / 4");
  expect(await page.evaluate(() => (window as any).__viewerTest.state.readCalls)).not.toContain(outside);
});

test("rapid navigation serializes decoding and discards old blob results", async ({ page }) => {
  await mockNative(page, { holdReads: [second] });
  await page.goto("/");
  await expect(page.locator("#image-layer img")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect.poll(() => page.evaluate(() => (window as any).__viewerTest.state.readCalls.length)).toBe(2);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await page.evaluate((path) => (window as any).__viewerTest.releaseRead(path), second);
  await expect(page).toHaveTitle("사진 10.webp — Simple Image Viewer");
  const state = await page.evaluate(() => (window as any).__viewerTest.state);
  expect(state.readCalls).toEqual([first, second, last]);
  expect(state.maxActiveReads).toBe(1);
  expect(state.revokedUrls.length).toBe(2);
  expect(state.titles).not.toContain("사진 2.png — Simple Image Viewer");
});

test("second-instance event supersedes a delayed startup path", async ({ page }) => {
  await mockNative(page, { holdLaunch: true });
  await page.goto("/");
  await expect.poll(() => page.evaluate(() => (window as any).__viewerTest.hasListener("open-file"))).toBe(true);
  await emit(page, "open-file", outside);
  await expect(page).toHaveTitle("새 이미지.png — Simple Image Viewer");
  await page.evaluate(() => (window as any).__viewerTest.releaseLaunch());
  await expect.poll(() => page.evaluate(() => (window as any).__viewerTest.state.launchReturned)).toBe(true);
  await expect(page.locator("#counter")).toHaveText("1 / 1");
  await expect(page.locator("#file-name")).toHaveText("새 이미지.png");
  expect(await page.evaluate(() => (window as any).__viewerTest.state.readCalls)).toEqual([outside]);
});

test("native drag drop, file dialog, and fullscreen actions are wired", async ({ page }) => {
  await mockNative(page, { launch: null });
  await page.goto("/");
  await expect.poll(() => page.evaluate(() => (window as any).__viewerTest.hasListener("tauri://drag-drop"))).toBe(true);
  await emit(page, "tauri://drag-enter", { paths: [outside], position: { x: 200, y: 200 } });
  await expect(page.locator("#drop-overlay")).toBeVisible();
  await emit(page, "tauri://drag-drop", { paths: [outside], position: { x: 200, y: 200 } });
  await expect(page.locator("#drop-overlay")).toBeHidden();
  await expect(page).toHaveTitle("새 이미지.png — Simple Image Viewer");
  await page.evaluate((path) => { (window as any).__viewerTest.state.dialogPath = path; }, second);
  await page.keyboard.press("Control+o");
  await expect(page).toHaveTitle("사진 2.png — Simple Image Viewer");
  await page.keyboard.press("F11");
  await expect.poll(() => page.evaluate(() => (window as any).__viewerTest.state.fullscreen)).toBe(true);
  await page.keyboard.press("Escape");
  await expect.poll(() => page.evaluate(() => (window as any).__viewerTest.state.fullscreen)).toBe(false);
});
