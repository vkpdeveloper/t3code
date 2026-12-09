import { describe, expect, it } from "@effect/vitest";

import { BOT_PET_BASE_STATES, botPetStateIdFromMotion, locateBotPetState } from "./botPets.ts";

describe("bot pet sheets", () => {
  it("finds base states on the bundled sheet and learned ones on the overlay", () => {
    const pet = { states: BOT_PET_BASE_STATES };
    const overlay = { states: ["stretching", "zoomies", "begging"] };
    expect(locateBotPetState(pet, overlay, "oops")).toEqual({ sheet: "base", row: 4, column: 4 });
    expect(locateBotPetState(pet, overlay, "stretching")).toEqual({
      sheet: "overlay",
      row: 0,
      column: 0,
    });
    expect(locateBotPetState(pet, overlay, "begging")).toEqual({
      sheet: "overlay",
      row: 1,
      column: 0,
    });
    expect(locateBotPetState(pet, undefined, "zoomies")).toBeNull();
  });

  it("names a learned motion without reusing a state id", () => {
    expect(botPetStateIdFromMotion("Zoomies!", [...BOT_PET_BASE_STATES])).toBe("zoomies");
    expect(botPetStateIdFromMotion("happy", [...BOT_PET_BASE_STATES])).toBe("happy-2");
    expect(botPetStateIdFromMotion("123 ✨", [])).toBe("motion");
  });
});
