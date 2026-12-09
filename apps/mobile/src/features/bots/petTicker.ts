import { makeMutable } from "react-native-reanimated";

/** About 7 frames a second: a 4-frame loop takes just over half a second. */
export const PET_FRAME_MS = 140;

/**
 * One clock for every moving pet. Each tick is one write to a shared value, which only the
 * avatars that are playing read on the UI thread, so no React row re-renders per frame and the
 * timer stops when no pet is moving.
 */
export const petTick = makeMutable(0);

let jsTick = 0;
let holders = 0;
let timer: ReturnType<typeof setInterval> | null = null;

export function currentPetTick(): number {
  return jsTick;
}

/** Keeps the clock running until the returned release is called. */
export function retainPetTicker(): () => void {
  holders += 1;
  if (timer === null) {
    timer = setInterval(() => {
      jsTick += 1;
      petTick.set(jsTick);
    }, PET_FRAME_MS);
  }
  let released = false;
  return () => {
    if (released) return;
    released = true;
    holders -= 1;
    if (holders === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  };
}
