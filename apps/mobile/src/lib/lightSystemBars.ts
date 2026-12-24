import { useAtomSet } from "@effect/atom-react";
import * as Atom from "effect/reactivity/Atom";
import { useEffect } from "react";

/** How many screens drawn on black are showing. The app root owns the system bar style. */
export const lightSystemBarHoldsAtom = Atom.make(0).pipe(Atom.keepAlive);

/** Light status and navigation bar icons while `active`, for screens that are black in every theme. */
export function useLightSystemBars(active: boolean) {
  const setHolds = useAtomSet(lightSystemBarHoldsAtom);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the system bars belong to the window, outside React, and the app root applies the shared count to them
  useEffect(() => {
    if (!active) return;
    setHolds((holds) => holds + 1);
    return () => setHolds((holds) => holds - 1);
  }, [active, setHolds]);
}
