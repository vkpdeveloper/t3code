import type { DesktopDriftOverlayBridge, DriftOverlayState } from "@t3tools/contracts";
import { useGT } from "gt-react";
import { useEffect, useState } from "react";

import { T3AppIcon } from "../T3AppIcon";

const HIDDEN: DriftOverlayState = {
  phase: "hidden",
  hearing: false,
  partial: null,
  error: null,
  screen: null,
};

/**
 * Drift's pill: the T3 Code mark, with a ring that follows the microphone while Drift listens and
 * an arc that turns while it works, what the user is saying, and stop. Motion is transform and
 * opacity only, and the arc exists only while Drift works.
 */
export function DriftOverlay({ bridge }: { readonly bridge: DesktopDriftOverlayBridge }) {
  const gt = useGT();
  const [state, setState] = useState(HIDDEN);
  const [level, setLevel] = useState(0);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- shows the state the desktop sends
  useEffect(() => bridge.onState(setState), [bridge]);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- follows the microphone level the desktop forwards
  useEffect(
    () =>
      bridge.onLevel((next) =>
        setLevel((current) => (Math.abs(next - current) < 0.02 ? current : next)),
      ),
    [bridge],
  );
  if (state.phase === "hidden") return null;
  const working = state.phase === "working";
  const label =
    state.phase === "error"
      ? (state.error ?? gt`Something went wrong`)
      : state.partial !== null
        ? state.partial
        : state.phase === "starting"
          ? gt`Starting`
          : working
            ? gt`Working`
            : gt`Listening`;
  const voice = state.phase === "listening" || working ? level : 0;
  return (
    <div className="flex h-screen items-start justify-center pt-2 font-sans">
      <div className="flex h-11 max-w-[404px] items-center gap-2.5 rounded-full border border-border bg-popover py-1 ps-1.5 pe-1.5 text-popover-foreground shadow-lg">
        <div className="relative grid size-8 shrink-0 place-items-center">
          <span
            aria-hidden
            className="absolute inset-0 rounded-full bg-primary/50 transition-[transform,opacity] duration-75 ease-linear"
            style={{ transform: `scale(${1 + voice * 0.45})`, opacity: 0.15 + voice * 0.85 }}
          />
          {working ? (
            <span
              aria-hidden
              className="absolute -inset-0.5 animate-spin rounded-full"
              style={{
                background:
                  "conic-gradient(from 0deg, transparent 0turn, var(--color-primary) 0.25turn, transparent 0.3turn)",
                mask: "radial-gradient(circle, transparent 62%, black 64%)",
              }}
            />
          ) : null}
          <T3AppIcon className="relative size-7 rounded-full" />
        </div>
        <span
          className={
            state.phase === "error"
              ? "min-w-0 truncate pe-1 text-13 text-muted-foreground"
              : state.partial !== null
                ? "min-w-0 truncate pe-1 text-13"
                : "min-w-0 truncate pe-1 text-13 font-medium"
          }
        >
          {label}
        </span>
        {state.phase === "error" ? null : (
          <button
            type="button"
            aria-label={gt`Stop`}
            className="grid size-7 shrink-0 cursor-default place-items-center rounded-full bg-foreground/10 text-foreground outline-none hover:bg-foreground/15 focus-visible:ring-2 focus-visible:ring-foreground/40 focus-visible:ring-inset"
            onClick={() => bridge.stop()}
          >
            <span className="size-2.5 rounded-xs bg-current" />
          </button>
        )}
      </div>
    </div>
  );
}
