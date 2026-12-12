interface Rect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

/** How often a watching pet checks the user's window; each check is a tiny capture. */
export const WATCH_CHECK_MS = 3_000;
/** At most one look this often, however much the window changes. */
export const WATCH_LOOK_GAP_MS = 45_000;
/** Away from the computer this long, the pet stops checking until the user is back. */
export const WATCH_AWAY_SECONDS = 120;
/** Mean brightness change, out of 1, that counts as the window changing (a scroll, new text). */
const CHANGE_THRESHOLD = 0.035;
/** The user's window must be this far off before the pet walks over. */
const FOLLOW_MIN_PX = 160;

export const SIGNATURE_SIZE = { width: 32, height: 20 } as const;

/** Grey levels of a BGRA bitmap at `SIGNATURE_SIZE`, for comparing two looks cheaply. */
export function brightnessSignature(bgra: Uint8Array): Uint8Array {
  const pixels = Math.floor(bgra.length / 4);
  const grey = new Uint8Array(pixels);
  for (let index = 0; index < pixels; index++) {
    const offset = index * 4;
    grey[index] = Math.round(
      0.114 * bgra[offset]! + 0.587 * bgra[offset + 1]! + 0.299 * bgra[offset + 2]!,
    );
  }
  return grey;
}

/** Whether the window looks different: another size, or enough of it changed brightness. */
export function signatureChanged(before: Uint8Array | null, after: Uint8Array): boolean {
  if (before === null || before.length !== after.length) return true;
  let total = 0;
  for (let index = 0; index < after.length; index++) {
    total += Math.abs(after[index]! - before[index]!);
  }
  return total / after.length / 255 > CHANGE_THRESHOLD;
}

/**
 * What a watching pet does on each check: notes a change, then looks once the window has held
 * still for a check (the user stopped scrolling or typing), and no sooner than the gap after the
 * last look. Moving to another window counts as a change.
 */
export interface WatchProgress {
  readonly windowKey: string | null;
  readonly signature: Uint8Array | null;
  /** The window changed since the last look. */
  readonly dirty: boolean;
  readonly lastLookAtMs: number;
}

export const WATCH_START: WatchProgress = {
  windowKey: null,
  signature: null,
  dirty: false,
  lastLookAtMs: 0,
};

export function watchStep(
  progress: WatchProgress,
  check: { readonly windowKey: string; readonly signature: Uint8Array; readonly nowMs: number },
): { readonly progress: WatchProgress; readonly look: boolean; readonly movedWindow: boolean } {
  const movedWindow = progress.windowKey !== null && progress.windowKey !== check.windowKey;
  const changed =
    progress.windowKey !== check.windowKey || signatureChanged(progress.signature, check.signature);
  const seen = { windowKey: check.windowKey, signature: check.signature };
  if (changed) {
    // The first check only learns the window; it is not news.
    return {
      progress: { ...progress, ...seen, dirty: progress.windowKey !== null || progress.dirty },
      look: false,
      movedWindow,
    };
  }
  const look = progress.dirty && check.nowMs - progress.lastLookAtMs >= WATCH_LOOK_GAP_MS;
  return {
    progress: look
      ? { ...seen, dirty: false, lastLookAtMs: check.nowMs }
      : { ...progress, ...seen },
    look,
    movedWindow: false,
  };
}

/**
 * How far a watching pet walks along the bottom of its screen to sit by the user's window: under
 * its right edge, inside the work area. Zero when the window is on another display, or close.
 */
export function followDistance(input: {
  readonly petX: number;
  readonly petSize: number;
  readonly window: Rect;
  readonly workArea: Rect;
}): number {
  const { window, workArea, petSize } = input;
  const centerX = window.x + window.width / 2;
  const centerY = window.y + window.height / 2;
  const onDisplay =
    centerX >= workArea.x &&
    centerX <= workArea.x + workArea.width &&
    centerY >= workArea.y &&
    centerY <= workArea.y + workArea.height;
  if (!onDisplay) return 0;
  const target = Math.min(
    Math.max(window.x + window.width - petSize, workArea.x + petSize / 2),
    workArea.x + workArea.width - petSize / 2,
  );
  const dx = Math.round(target - input.petX);
  return Math.abs(dx) < FOLLOW_MIN_PX ? 0 : dx;
}
