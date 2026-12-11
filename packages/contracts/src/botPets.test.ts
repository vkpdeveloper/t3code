import { describe, expect, it } from "@effect/vitest";

import {
  BOT_PET_BASE_STATES,
  BUILT_IN_BOT_PET_BODIES,
  BUILT_IN_BOT_PET_IDS,
  botPetFit,
  botPetMotionMoods,
  botPetStateIdFromMotion,
  locateBotPetState,
} from "./botPets.ts";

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

  it("plays a near state for one a sheet was drawn without", () => {
    // A sheet drawn before calling and answering.
    const pet = { states: BOT_PET_BASE_STATES.slice(0, 10) };
    expect(locateBotPetState(pet, undefined, "calling")).toEqual(
      locateBotPetState(pet, undefined, "searching"),
    );
    expect(locateBotPetState(pet, undefined, "answering")).toEqual(
      locateBotPetState(pet, undefined, "greeting"),
    );
    expect(locateBotPetState({ states: BOT_PET_BASE_STATES }, undefined, "calling")).toEqual({
      sheet: "base",
      row: 5,
      column: 0,
    });
  });

  it("reads a learned motion's mood from its words unless one was stored", () => {
    expect(botPetMotionMoods("stretching")).toEqual(["tired"]);
    expect(botPetMotionMoods("whisker-clean")).toEqual(["playful"]);
    expect(botPetMotionMoods("tail-wag")).toEqual(["happy"]);
    expect(botPetMotionMoods("stretching", { stretching: ["celebrating"] })).toEqual([
      "celebrating",
    ]);
  });

  it("names a learned motion without reusing a state id", () => {
    expect(botPetStateIdFromMotion("Zoomies!", [...BOT_PET_BASE_STATES])).toBe("zoomies");
    expect(botPetStateIdFromMotion("happy", [...BOT_PET_BASE_STATES])).toBe("happy-2");
    expect(botPetStateIdFromMotion("123 ✨", [])).toBe("motion");
  });

  it("fits every base state of every built-in pet inside its square, standing on one baseline", () => {
    const feet = new Set<number>();
    for (const petId of BUILT_IN_BOT_PET_IDS) {
      const fit = botPetFit(petId);
      const { cell, reach } = BUILT_IN_BOT_PET_BODIES[petId];
      // Thousandths of the square's side, past floating-point noise.
      const x = (pixels: number) => Math.round((fit.left + (pixels / cell) * fit.cell) * 1000);
      const y = (pixels: number) => Math.round((fit.top + (pixels / cell) * fit.cell) * 1000);
      expect(x(reach.left)).toBeGreaterThanOrEqual(0);
      expect(x(reach.right)).toBeLessThanOrEqual(1000);
      expect(y(reach.top)).toBeGreaterThanOrEqual(0);
      expect(y(reach.bottom)).toBeLessThanOrEqual(1000);
      if (petId !== "goldfish") feet.add(y(reach.bottom));
    }
    expect(feet.size).toBe(1);
  });
});
