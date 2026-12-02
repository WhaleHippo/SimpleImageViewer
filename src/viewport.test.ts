import { describe, expect, it } from "vitest";
import { adjacentIndex, fitImage, MAX_SCALE, MIN_SCALE, zoomAt } from "./viewport";

describe("image viewport", () => {
  it("keeps the image pixel under the pointer fixed while zooming", () => {
    const view = { scale: 0.5, x: 100, y: -80 };
    const pointer = { x: 230, y: 50 };
    const result = zoomAt(view, 1.5, pointer);
    expect((pointer.x - result.x) / result.scale).toBe((pointer.x - view.x) / view.scale);
    expect((pointer.y - result.y) / result.scale).toBe((pointer.y - view.y) / view.scale);
  });

  it("clamps zoom and never enlarges a small image in fit mode", () => {
    expect(zoomAt({ scale: 1, x: 0, y: 0 }, 100, { x: 0, y: 0 }).scale).toBe(MAX_SCALE);
    expect(zoomAt({ scale: 1, x: 0, y: 0 }, 0, { x: 0, y: 0 }).scale).toBe(MIN_SCALE);
    expect(fitImage({ width: 50, height: 50 }, { width: 1000, height: 800 }).scale).toBe(1);
    expect(fitImage({ width: 2000, height: 1000 }, { width: 1048, height: 848 }).scale).toBe(0.5);
  });

  it("stops navigation at folder boundaries", () => {
    expect(adjacentIndex(0, -1, 10)).toBe(0);
    expect(adjacentIndex(9, 1, 10)).toBe(9);
    expect(adjacentIndex(3, 1, 10)).toBe(4);
  });
});
