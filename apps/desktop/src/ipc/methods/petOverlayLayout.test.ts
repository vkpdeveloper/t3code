import { describe, expect, it } from "vite-plus/test";

import { clampPetAnchor, petBaseSize, petSize, petWindowLayout } from "./petOverlayLayout.ts";

const macBookAir = { x: 0, y: 25, width: 1440, height: 875 };

describe("desktop pet layout", () => {
  it("sizes the pet to the display and the user's scale, within limits", () => {
    expect(petBaseSize(macBookAir)).toBe(72);
    expect(petBaseSize({ x: 0, y: 0, width: 2560, height: 1415 })).toBe(85);
    expect(petBaseSize({ x: 0, y: 0, width: 6000, height: 4000 })).toBe(160);
    expect(petSize(72, 0.5)).toBe(56);
    expect(petSize(160, 1.4)).toBe(220);
  });

  it("puts the bubble below near the top and keeps the window on the screen", () => {
    const size = 72;
    const low = petWindowLayout({ x: 1400, y: 890 }, macBookAir, size);
    expect(low.below).toBe(false);
    expect(low.bounds.x + low.bounds.width).toBeLessThanOrEqual(1440);
    // Clamped at the right edge, the pet sits right of the window's center.
    expect(low.petLeft + size / 2).toBeGreaterThan(low.bounds.width / 2);
    const high = petWindowLayout(
      clampPetAnchor({ x: 700, y: 0 }, macBookAir, size),
      macBookAir,
      size,
    );
    expect(high.below).toBe(true);
    expect(high.bounds.y).toBe(25);
  });
});
