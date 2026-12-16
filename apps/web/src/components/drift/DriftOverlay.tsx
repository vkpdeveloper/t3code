import type { DesktopDriftOverlayBridge, DriftOverlayState } from "@t3tools/contracts";
import { useGT } from "gt-react";
import { useEffect, useState } from "react";

import { T3AppIcon } from "../T3AppIcon";

const HIDDEN: DriftOverlayState = { phase: "hidden", error: null };

/** Drift's pill: the T3 Code icon over what Drift is doing, with a stop button. */
export function DriftOverlay({ bridge }: { readonly bridge: DesktopDriftOverlayBridge }) {
  const gt = useGT();
  const [state, setState] = useState(HIDDEN);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- shows the state the desktop sends
  useEffect(() => bridge.onState(setState), [bridge]);
  if (state.phase === "hidden") return null;
  const label =
    state.phase === "listening"
      ? gt`Listening`
      : state.phase === "working"
        ? gt`Working`
        : (state.error ?? gt`Something went wrong`);
  return (
    <div className="flex h-screen flex-col items-center gap-1.5 pt-1 font-sans">
      <T3AppIcon className="size-9 rounded-xl shadow-md" />
      <div className="flex max-w-[212px] items-center gap-2 rounded-full border bg-popover py-1 ps-3 pe-1 text-13 text-popover-foreground shadow-lg">
        <span className={state.phase === "error" ? "truncate pe-2 text-muted-foreground" : ""}>
          {label}
        </span>
        {state.phase === "error" ? null : (
          <button
            type="button"
            aria-label={gt`Stop`}
            className="grid size-5 shrink-0 cursor-default place-items-center rounded-full bg-foreground text-popover outline-none focus-visible:ring-2 focus-visible:ring-foreground/40 focus-visible:ring-inset"
            onClick={() => bridge.stop()}
          >
            <span className="size-2 rounded-xs bg-current" />
          </button>
        )}
      </div>
    </div>
  );
}
