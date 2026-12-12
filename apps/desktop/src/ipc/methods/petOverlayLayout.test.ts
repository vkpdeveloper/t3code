import { describe, expect, it } from "vite-plus/test";

import {
  clampPetAnchor,
  NO_ROOM,
  petBaseSize,
  petSize,
  petWindowLayout,
  petWindowPin,
  petWindowSpan,
} from "./petOverlayLayout.ts";

const macBookAir = { x: 0, y: 25, width: 1440, height: 875 };
const bubble = { width: 300, height: 80 };

describe("desktop pet layout", () => {
  it("sizes the pet to the display and the user's scale, within limits", () => {
    expect(petBaseSize(macBookAir)).toBe(72);
    expect(petBaseSize({ x: 0, y: 0, width: 2560, height: 1415 })).toBe(85);
    expect(petBaseSize({ x: 0, y: 0, width: 6000, height: 4000 })).toBe(160);
    expect(petSize(72, 0.5)).toBe(56);
    expect(petSize(160, 1.4)).toBe(220);
  });

  it("holds just the pet until a bubble shows, then grows above it", () => {
    const size = 72;
    const anchor = { x: 700, y: 890 };
    const alone = petWindowLayout(anchor, macBookAir, size);
    expect(alone.bounds.width).toBeLessThan(size + 30);
    expect(alone.bounds.height).toBeLessThan(size + 15);
    const talking = petWindowLayout(anchor, macBookAir, size, bubble);
    expect(talking.bounds.width).toBe(300);
    expect(talking.bounds.height).toBeGreaterThan(size + 80);
    // The pet keeps its spot on screen, and the window grows up from its feet.
    expect(talking.bounds.y + talking.bounds.height).toBe(alone.bounds.y + alone.bounds.height);
    expect(talking.bounds.x + talking.petLeft).toBe(alone.bounds.x + alone.petLeft);
  });

  it("puts the bubble below near the top and keeps the window on the screen", () => {
    const size = 72;
    const low = petWindowLayout({ x: 1400, y: 890 }, macBookAir, size, bubble);
    expect(low.below).toBe(false);
    expect(low.bounds.x + low.bounds.width).toBe(1440);
    // Clamped at the right edge, the pet sits right of the window's center.
    expect(low.petLeft + size / 2).toBeGreaterThan(low.bounds.width / 2);
    const high = petWindowLayout(
      clampPetAnchor({ x: 700, y: 0 }, macBookAir, size),
      macBookAir,
      size,
      bubble,
    );
    expect(high.below).toBe(true);
    expect(high.petTop).toBeLessThan(15);
  });

  it("stretches to the nearer screen edge for a visitor, or the far one when the pet is too close", () => {
    const size = 72;
    const visit = petWindowLayout({ x: 1000, y: 890 }, macBookAir, size, NO_ROOM, true);
    expect(visit.visitFrom).toBe("right");
    expect(visit.bounds.x + visit.bounds.width).toBe(1440);
    const corner = petWindowLayout({ x: 1400, y: 890 }, macBookAir, size, NO_ROOM, true);
    expect(corner.visitFrom).toBe("left");
    expect(corner.bounds.x).toBe(0);
  });

  it("covers both ends of a stroll, then the pin keeps the far edge as it shrinks back", () => {
    const size = 72;
    const from = { x: 600, y: 890 };
    const to = { x: 800, y: 890 };
    const resting = petWindowSpan(from, null, macBookAir, size).bounds;
    const walking = petWindowSpan(from, to, macBookAir, size);
    expect(walking.bounds.width).toBe(resting.width + 200);
    expect(petWindowPin(resting, walking.bounds).x).toBe("left");
    const arrived = petWindowSpan(to, null, macBookAir, size).bounds;
    expect(petWindowPin(walking.bounds, arrived).x).toBe("right");
    // A bubble grows the window evenly around the pet, and from the pet's feet.
    const talking = petWindowSpan(to, null, macBookAir, size, bubble).bounds;
    expect(petWindowPin(arrived, talking)).toEqual({ x: "center", y: "bottom" });
  });
});
