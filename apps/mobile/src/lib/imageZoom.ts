export type Zoom = { readonly scale: number; readonly x: number; readonly y: number };
export type Size = { readonly width: number; readonly height: number };
type Point = { readonly x: number; readonly y: number };

export const FIT: Zoom = { scale: 1, x: 0, y: 0 };

/** How far zoomed content may move from the frame center before it uncovers an edge. */
export function zoomBounds(scale: number, frame: Size, content: Size = frame) {
  "worklet";
  return {
    maxX: Math.max(0, (scale * content.width - frame.width) / 2),
    maxY: Math.max(0, (scale * content.height - frame.height) / 2),
  };
}

/**
 * Keeps zoomed content covering the frame, and centered on an axis it does not fill.
 * Translation is about the frame center; `content` is the unzoomed size, centered in the frame.
 */
export function clampZoom(zoom: Zoom, frame: Size, maxScale: number, content: Size = frame): Zoom {
  "worklet";
  const scale = Math.min(Math.max(zoom.scale, 1), maxScale);
  const { maxX, maxY } = zoomBounds(scale, frame, content);
  return {
    scale,
    x: Math.min(Math.max(zoom.x, -maxX), maxX),
    y: Math.min(Math.max(zoom.y, -maxY), maxY),
  };
}

/** Zooms to `scale` so the content point under `from` lands under `to`. Points are frame-center relative. */
export function zoomAtFocal(start: Zoom, from: Point, to: Point, scale: number): Zoom {
  "worklet";
  const contentX = (from.x - start.x) / start.scale;
  const contentY = (from.y - start.y) / start.scale;
  return { scale, x: to.x - scale * contentX, y: to.y - scale * contentY };
}

/** The size `content` takes when contained in `frame`, scaled up or down. */
export function containSize(content: Size, frame: Size): Size {
  "worklet";
  const ratio = Math.min(frame.width / content.width, frame.height / content.height);
  return { width: content.width * ratio, height: content.height * ratio };
}
