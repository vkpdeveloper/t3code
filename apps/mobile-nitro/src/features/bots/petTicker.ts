import { BOT_PET_FRAME_MS } from "@t3tools/contracts/botPets";

export const PET_FRAME_MS = BOT_PET_FRAME_MS;

/**
 * One clock for every moving pet. Each avatar that plays moves its own native view on a tick, so no
 * React row re-renders per frame, and the timer stops when no pet is moving.
 */
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setInterval> | null = null;

/** Calls `onTick` on every pet frame until the returned release is called. */
export function onPetTick(onTick: () => void): () => void {
  listeners.add(onTick);
  timer ??= setInterval(() => {
    for (const listener of listeners) listener();
  }, PET_FRAME_MS);
  return () => {
    listeners.delete(onTick);
    if (listeners.size === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  };
}
