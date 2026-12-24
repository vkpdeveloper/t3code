import { offlineEnvironmentIds } from "@t3tools/client-runtime/state/workspace";
import * as Atom from "effect/reactivity/Atom";

import { unreachableEnvironmentIdsAtom } from "./threads";
import { workspaceConnections } from "./workspace";

/** The enabled environments that do not answer, once that lasts longer than a quick reconnect. */
export const offlineEnvironmentIdsAtom = Atom.make((get) =>
  offlineEnvironmentIds(
    get(workspaceConnections.environmentsAtom),
    get(unreachableEnvironmentIdsAtom),
  ),
).pipe(Atom.withLabel("mobile:offline-environment-ids"));
