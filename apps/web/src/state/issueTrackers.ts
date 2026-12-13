import { createIssueTrackerEnvironmentAtoms } from "@t3tools/client-runtime/state/issue-trackers";

import { connectionAtomRuntime } from "../connection/runtime";
import { environmentAtomList } from "./environmentAtomList";
import { environmentQueryDataAtom } from "./query";

export const issueTrackerEnvironment = createIssueTrackerEnvironmentAtoms(connectionAtomRuntime);

/** Each environment's tracker connections and bindings, in the order of the ids. */
export const issueTrackerConnectionListsAtom = environmentAtomList(
  "issue-trackers:connection-lists",
  (environmentId) =>
    environmentQueryDataAtom(issueTrackerEnvironment.connections({ environmentId, input: {} })),
);
