import * as Effect from "effect/Effect";

import * as PlaneApi from "./PlaneApi.ts";
import * as PlaneIssueTracker from "./PlaneIssueTracker.ts";

/**
 * The Plane Cloud tracker over its own REST client. Needs the platform HttpClient, and the
 * server's `IssueTrackerHost` for the workspace slug and API key saved in Settings.
 */
export const make = PlaneIssueTracker.make.pipe(
  Effect.provideServiceEffect(PlaneApi.PlaneApi, PlaneApi.make),
);
