import { describe, expect, it } from "vite-plus/test";

import { clampZoom, containSize, zoomAtFocal } from "./imageZoom";

const frame = { width: 400, height: 800 };

describe("clampZoom", () => {
  it("stops a frame-filling image at its edges", () => {
    expect(clampZoom({ scale: 2, x: 1000, y: -1000 }, frame, 6)).toEqual({
      scale: 2,
      x: 200,
      y: -400,
    });
  });

  it("keeps a letterboxed image centered on the axis it does not fill", () => {
    const content = containSize({ width: 1600, height: 800 }, frame);
    expect(content).toEqual({ width: 400, height: 200 });
    // At 3x the image is 1200x600: wider than the frame, still shorter than it.
    expect(clampZoom({ scale: 3, x: -900, y: 150 }, frame, 6, content)).toEqual({
      scale: 3,
      x: -400,
      y: 0,
    });
  });

  it("limits the scale to fit and the maximum", () => {
    expect(clampZoom({ scale: 0.5, x: 10, y: 10 }, frame, 6).scale).toBe(1);
    expect(clampZoom({ scale: 9, x: 0, y: 0 }, frame, 6).scale).toBe(6);
  });
});

describe("zoomAtFocal", () => {
  it("keeps the content under the fingers in place as it zooms", () => {
    const start = { scale: 2, x: 30, y: -40 };
    const focal = { x: 100, y: -50 };
    const zoomed = zoomAtFocal(start, focal, focal, 3);
    const contentPoint = (zoom: typeof start) => ({
      x: (focal.x - zoom.x) / zoom.scale,
      y: (focal.y - zoom.y) / zoom.scale,
    });
    expect(contentPoint(zoomed)).toEqual(contentPoint(start));
  });
});
