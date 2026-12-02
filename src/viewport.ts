export interface Viewport {
  scale: number;
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

export const MIN_SCALE = 0.001;
export const MAX_SCALE = 32;

/** Positions are relative to the centre of the viewing area. */
export function zoomAt(view: Viewport, factor: number, point: { x: number; y: number }): Viewport {
  const scale = Math.max(MIN_SCALE, Math.min(MAX_SCALE, view.scale * factor));
  const ratio = scale / view.scale;
  return { scale, x: point.x - (point.x - view.x) * ratio, y: point.y - (point.y - view.y) * ratio };
}

export function fitImage(image: Size, area: Size): Viewport {
  const width = Math.max(1, area.width - 48);
  const height = Math.max(1, area.height - 48);
  return { scale: Math.max(MIN_SCALE, Math.min(1, width / image.width, height / image.height)), x: 0, y: 0 };
}

export function adjacentIndex(index: number, direction: number, count: number): number {
  return Math.max(0, Math.min(count - 1, index + direction));
}
