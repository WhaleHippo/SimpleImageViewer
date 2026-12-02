import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { LatestTask } from "./latest-task";
import { adjacentIndex, fitImage, zoomAt } from "./viewport";
import type { Viewport } from "./viewport";
import "./style.css";

interface ImageEntry { path: string; name: string }
interface Gallery { directory: string; files: ImageEntry[]; index: number }
interface LoadedImage { image: HTMLImageElement; url: string }

const icons = {
  image: '<rect x="3" y="3" width="18" height="18" rx="4"/><circle cx="8" cy="8" r="1.5"/><path d="m3 16 5-5 4 4 3-3 6 6"/>',
  folder: '<path d="M3 8V6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v1"/><path d="M4 10h16a1 1 0 0 1 1 1.2l-1.5 7a2 2 0 0 1-2 1.8H5a2 2 0 0 1-2-2V11a1 1 0 0 1 1-1Z"/>',
  left: '<path d="m14 6-6 6 6 6"/>',
  right: '<path d="m10 6 6 6-6 6"/>',
  fit: '<path d="M8 3H3v5m13-5h5v5M3 16v5h5m13-5v5h-5"/><rect x="7" y="7" width="10" height="10" rx="1"/>',
  full: '<path d="M8 3H3v5m13-5h5v5M3 16v5h5m13-5v5h-5"/>',
  help: '<circle cx="12" cy="12" r="9"/><path d="M9.5 9a2.5 2.5 0 0 1 5 .5c0 2-2.5 2-2.5 4M12 17h.01"/>',
};
const icon = (name: keyof typeof icons) => `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${icons[name]}</svg>`;

document.querySelector<HTMLDivElement>("#app")!.innerHTML = `
  <header class="toolbar">
    <div class="brand" aria-label="Simple Image Viewer">${icon("image")}<span>Simple<span class="brand-light"> Image Viewer</span></span></div>
    <div class="toolbar-group navigation">
      <button id="previous" class="icon-button" title="이전 이미지 (← / ↑)" aria-label="이전 이미지" disabled>${icon("left")}</button>
      <span id="counter" class="counter" aria-live="polite">— / —</span>
      <button id="next" class="icon-button" title="다음 이미지 (→ / ↓)" aria-label="다음 이미지" disabled>${icon("right")}</button>
    </div>
    <div class="toolbar-group actions">
      <button id="fit" class="icon-button" title="화면에 맞춤 (0)" aria-label="화면에 맞춤" disabled>${icon("fit")}</button>
      <button id="actual" class="text-button" title="실제 크기 (1)" disabled>100%</button>
      <span class="separator"></span>
      <button id="fullscreen" class="icon-button" title="전체 화면 (F11)" aria-label="전체 화면">${icon("full")}</button>
      <button id="help" class="icon-button" title="단축키 (?)" aria-label="단축키 보기">${icon("help")}</button>
      <button id="open" class="open-button" title="이미지 열기 (Ctrl+O)">${icon("folder")}<span>열기</span></button>
    </div>
  </header>
  <main id="viewport" class="viewport" tabindex="0" aria-label="이미지 보기 영역">
    <div id="image-layer" class="image-layer"></div>
    <section id="empty" class="empty-state">
      <div class="empty-icon">${icon("image")}</div>
      <h1>이미지에 집중하세요.</h1>
      <p id="empty-description">이미지를 끌어 놓거나 파일을 열어 시작하세요.<br>같은 폴더의 이미지가 함께 준비됩니다.</p>
      <button id="empty-open" class="primary-button">${icon("folder")}이미지 열기<span>Ctrl O</span></button>
      <p id="formats" class="formats">JPG · PNG · WebP · GIF · BMP · TIFF 외</p>
    </section>
    <div id="loading" class="loading" role="status" hidden><span class="spinner"></span><span>이미지를 여는 중…</span></div>
    <section id="error" class="error-state" role="alert" hidden><span class="error-mark">!</span><h2>이미지를 열 수 없습니다</h2><p id="error-message"></p><p class="error-hint">다른 이미지를 열거나 방향키로 이동할 수 있습니다.</p><button id="retry" class="secondary-button">다시 시도</button></section>
    <div id="drop-overlay" class="drop-overlay" hidden>${icon("folder")}<span>이미지를 놓아 열기</span></div>
  </main>
  <footer class="statusbar">
    <div class="file-status"><span id="file-name">열린 이미지 없음</span><span id="folder-name" class="folder-name"></span></div>
    <div class="image-status"><span id="dimensions"></span><span id="zoom"></span><span id="keyboard-hint">휠로 확대 · 방향키로 이동</span></div>
  </footer>
  <dialog id="help-dialog" class="help-dialog">
    <div class="dialog-heading"><h2>단축키</h2><button id="close-help" class="icon-button" aria-label="닫기">×</button></div>
    <dl><dt>이미지 열기</dt><dd><kbd>Ctrl</kbd> + <kbd>O</kbd></dd><dt>이전 / 다음 이미지</dt><dd><kbd>←</kbd> <kbd>→</kbd> 또는 <kbd>↑</kbd> <kbd>↓</kbd></dd><dt>확대 / 축소</dt><dd>마우스 휠 · <kbd>+</kbd> <kbd>−</kbd></dd><dt>확대한 이미지 이동</dt><dd>마우스로 드래그</dd><dt>화면에 맞춤 / 실제 크기</dt><dd><kbd>0</kbd> / <kbd>1</kbd></dd><dt>전체 화면 / 나가기</dt><dd><kbd>F11</kbd> / <kbd>Esc</kbd></dd></dl>
    <p>현재 폴더의 이미지만 파일명 순서로 탐색합니다.<br>움직이는 이미지는 첫 프레임으로 표시됩니다.</p>
  </dialog>
`;

function element<T extends HTMLElement = HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

const native = isTauri();
const viewport = element("viewport");
const imageLayer = element("image-layer");
const empty = element("empty");
const loading = element("loading");
const errorPanel = element("error");
const previousButton = element<HTMLButtonElement>("previous");
const nextButton = element<HTMLButtonElement>("next");
const fitButton = element<HTMLButtonElement>("fit");
const actualButton = element<HTMLButtonElement>("actual");
const helpDialog = element<HTMLDialogElement>("help-dialog");
let gallery: Gallery | null = null;
let current: LoadedImage | null = null;
let view: Viewport = { scale: 1, x: 0, y: 0 };
let fitMode = true;
let interactionVersion = 0;
let dialogOpen = false;
let lastPath: string | null = null;
let supportedExtensions: string[] = [];
let drag: { pointer: number; x: number; y: number; originX: number; originY: number } | null = null;

function dispose(image: LoadedImage): void {
  image.image.src = "";
  URL.revokeObjectURL(image.url);
}

function releaseImage(): void {
  endDrag();
  if (current) dispose(current);
  current = null;
  imageLayer.replaceChildren();
  fitButton.disabled = true;
  actualButton.disabled = true;
  element("dimensions").textContent = "";
  element("zoom").textContent = "";
}

function updateNavigation(): void {
  previousButton.disabled = !gallery || gallery.index === 0;
  nextButton.disabled = !gallery || gallery.index >= gallery.files.length - 1;
  element("counter").textContent = gallery ? `${gallery.index + 1} / ${gallery.files.length}` : "— / —";
  const entry = gallery?.files[gallery.index];
  element("file-name").textContent = entry?.name ?? "열린 이미지 없음";
  element("file-name").title = entry?.path ?? "";
  element("folder-name").textContent = gallery?.directory ?? "";
  element("folder-name").title = gallery?.directory ?? "";
}

function showError(error: unknown): void {
  loading.hidden = true;
  empty.hidden = true;
  errorPanel.hidden = false;
  element("error-message").textContent = error instanceof Error ? error.message : String(error);
}

function renderTransform(): void {
  if (!current) return;
  current.image.style.transform = `translate(${view.x}px, ${view.y}px) translate(-50%, -50%) scale(${view.scale})`;
  element("zoom").textContent = `${(view.scale * 100).toFixed(view.scale < 0.1 ? 1 : 0)}%`;
  fitButton.classList.toggle("selected", fitMode);
  fitButton.setAttribute("aria-pressed", String(fitMode));
  actualButton.classList.toggle("selected", !fitMode && view.scale === 1);
  actualButton.setAttribute("aria-pressed", String(!fitMode && view.scale === 1));
}

function fit(): void {
  if (!current) return;
  fitMode = true;
  view = fitImage({ width: current.image.naturalWidth, height: current.image.naturalHeight }, { width: viewport.clientWidth, height: viewport.clientHeight });
  renderTransform();
}

function actual(): void {
  if (!current) return;
  fitMode = false;
  view = { scale: 1, x: 0, y: 0 };
  renderTransform();
}

const images = new LatestTask<ImageEntry, LoadedImage>(
  async (entry) => {
    const bytes = await invoke<ArrayBuffer | number[]>("read_image", { path: entry.path });
    const buffer = bytes instanceof ArrayBuffer ? bytes : new Uint8Array(bytes).buffer;
    const url = URL.createObjectURL(new Blob([buffer], { type: "image/png" }));
    const image = new Image();
    image.alt = entry.name;
    image.draggable = false;
    image.src = url;
    try {
      await image.decode();
      return { image, url };
    } catch {
      URL.revokeObjectURL(url);
      throw new Error("이미지 표시 중 오류가 발생했습니다. 파일을 다시 열어 주세요.");
    }
  },
  (result, entry) => {
    releaseImage();
    current = result;
    imageLayer.replaceChildren(result.image);
    loading.hidden = true;
    errorPanel.hidden = true;
    fitButton.disabled = false;
    actualButton.disabled = false;
    element("dimensions").textContent = `${result.image.naturalWidth.toLocaleString()} × ${result.image.naturalHeight.toLocaleString()}`;
    fit();
    const title = `${entry.name} — Simple Image Viewer`;
    document.title = title;
    if (native) void getCurrentWindow().setTitle(title).catch(console.error);
  },
  (error) => showError(error),
  dispose,
);

function loadSelection(): void {
  const entry = gallery?.files[gallery.index];
  if (!entry) return;
  releaseImage();
  updateNavigation();
  empty.hidden = true;
  errorPanel.hidden = true;
  loading.hidden = false;
  images.request(entry);
}

const folders = new LatestTask<string, Gallery>(
  (path) => invoke<Gallery>("open_path", { path }),
  (result) => {
    gallery = result;
    loadSelection();
  },
  (error) => showError(error),
);

function openPath(path: string): void {
  interactionVersion++;
  lastPath = path;
  images.invalidate();
  releaseImage();
  gallery = null;
  updateNavigation();
  empty.hidden = true;
  errorPanel.hidden = true;
  loading.hidden = false;
  folders.request(path);
}

async function chooseFile(): Promise<void> {
  if (!native || dialogOpen) return;
  dialogOpen = true;
  try {
    const path = await open({
      multiple: false,
      directory: false,
      title: "이미지 열기",
      filters: [{ name: "이미지", extensions: supportedExtensions.length ? supportedExtensions : ["jpg", "jpeg", "png", "webp", "gif", "bmp", "ico", "tif", "tiff"] }],
    });
    if (typeof path === "string") openPath(path);
  } catch (error) {
    showError(error);
  } finally {
    dialogOpen = false;
  }
}

function navigate(direction: number): void {
  if (!gallery) return;
  const index = adjacentIndex(gallery.index, direction, gallery.files.length);
  if (index === gallery.index) return;
  gallery.index = index;
  loadSelection();
}

function zoom(factor: number, x = 0, y = 0): void {
  if (!current) return;
  fitMode = false;
  view = zoomAt(view, factor, { x, y });
  renderTransform();
}

async function toggleFullscreen(forceOff = false): Promise<void> {
  if (!native) return;
  try {
    const window = getCurrentWindow();
    await window.setFullscreen(forceOff ? false : !(await window.isFullscreen()));
  } catch (error) { console.error(error); }
}

element("open").addEventListener("click", () => void chooseFile());
element("empty-open").addEventListener("click", () => void chooseFile());
previousButton.addEventListener("click", () => navigate(-1));
nextButton.addEventListener("click", () => navigate(1));
fitButton.addEventListener("click", fit);
actualButton.addEventListener("click", actual);
element("fullscreen").addEventListener("click", () => void toggleFullscreen());
element("help").addEventListener("click", () => helpDialog.showModal());
element("close-help").addEventListener("click", () => helpDialog.close());
element("retry").addEventListener("click", () => gallery ? loadSelection() : lastPath && openPath(lastPath));
helpDialog.addEventListener("click", (event) => {
  if (event.target === helpDialog) {
    const bounds = helpDialog.getBoundingClientRect();
    if (event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom) helpDialog.close();
  }
});

viewport.addEventListener("wheel", (event) => {
  event.preventDefault();
  const bounds = viewport.getBoundingClientRect();
  const unit = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? viewport.clientHeight : 1;
  zoom(Math.exp(-Math.max(-240, Math.min(240, event.deltaY * unit)) * 0.002), event.clientX - bounds.left - bounds.width / 2, event.clientY - bounds.top - bounds.height / 2);
}, { passive: false });

viewport.addEventListener("pointerdown", (event) => {
  if (!current || event.button !== 0 || (event.target as HTMLElement).closest("button")) return;
  viewport.focus({ preventScroll: true });
  viewport.setPointerCapture(event.pointerId);
  drag = { pointer: event.pointerId, x: event.clientX, y: event.clientY, originX: view.x, originY: view.y };
  viewport.classList.add("dragging");
});
viewport.addEventListener("pointermove", (event) => {
  if (!drag || event.pointerId !== drag.pointer) return;
  fitMode = false;
  view.x = drag.originX + event.clientX - drag.x;
  view.y = drag.originY + event.clientY - drag.y;
  renderTransform();
});
function endDrag(): void { drag = null; viewport.classList.remove("dragging"); }
viewport.addEventListener("pointerup", endDrag);
viewport.addEventListener("pointercancel", endDrag);
viewport.addEventListener("lostpointercapture", endDrag);
viewport.addEventListener("dblclick", (event) => {
  if ((event.target as HTMLElement).closest("button")) return;
  if (fitMode) actual(); else fit();
});
viewport.addEventListener("contextmenu", (event) => event.preventDefault());
document.addEventListener("dragover", (event) => event.preventDefault());
document.addEventListener("drop", (event) => event.preventDefault());

document.addEventListener("keydown", (event) => {
  if (helpDialog.open) return;
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "o") {
    event.preventDefault(); void chooseFile(); return;
  }
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  const actions: Record<string, () => void> = {
    ArrowLeft: () => navigate(-1), ArrowUp: () => navigate(-1),
    ArrowRight: () => navigate(1), ArrowDown: () => navigate(1),
    "0": fit, "1": actual, "+": () => zoom(1.2), "=": () => zoom(1.2), "-": () => zoom(1 / 1.2),
    F11: () => void toggleFullscreen(), Escape: () => void toggleFullscreen(true),
    "?": () => helpDialog.showModal(),
  };
  const action = actions[event.key];
  if (action) { event.preventDefault(); action(); }
});

new ResizeObserver(() => { if (fitMode) fit(); }).observe(viewport);
window.addEventListener("beforeunload", () => { images.invalidate(); releaseImage(); });

async function initialize(): Promise<void> {
  if (!native) {
    element("empty-description").textContent = "브라우저에서는 화면 미리보기만 가능합니다. 이미지 파일은 데스크톱 앱에서 열어 주세요.";
    element<HTMLButtonElement>("open").disabled = true;
    element<HTMLButtonElement>("empty-open").disabled = true;
    element<HTMLButtonElement>("fullscreen").disabled = true;
    element("keyboard-hint").textContent = "데스크톱 앱 미리보기";
    return;
  }
  try {
    // Subscribe before reading the startup path so second-instance opens cannot be lost.
    const version = interactionVersion;
    await listen<string>("open-file", ({ payload }) => openPath(payload));
    const launchPath = await invoke<string | null>("get_launch_path");
    if (launchPath && version === interactionVersion) openPath(launchPath);
    supportedExtensions = await invoke<string[]>("supported_extensions");
    element("formats").title = supportedExtensions.map((extension) => extension.toUpperCase()).join(" · ");
    await getCurrentWebview().onDragDropEvent(({ payload }) => {
      element("drop-overlay").hidden = payload.type !== "enter" && payload.type !== "over";
      if (payload.type === "drop" && payload.paths.length) openPath(payload.paths[0]);
    });
  } catch (error) {
    showError(error);
  }
}

void initialize();
