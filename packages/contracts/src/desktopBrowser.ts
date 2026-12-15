import * as Schema from "effect/Schema";

import { EnvironmentId, ThreadId, TrimmedNonEmptyString } from "./baseSchemas.ts";

const TabKey = {
  threadId: TrimmedNonEmptyString,
  tabId: TrimmedNonEmptyString,
};

export const DesktopBrowserEvent = Schema.Union([
  Schema.Struct({ type: Schema.Literal("attached"), ...TabKey }),
  /** Its `<webview>` went away: closed, crashed, swapped, or devtools took the debugger. */
  Schema.Struct({ type: Schema.Literal("detached"), ...TabKey }),
  Schema.Struct({ type: Schema.Literal("cdp"), ...TabKey, message: Schema.String }),
  /**
   * The tab's page failed to load. The desktop starts a tab's first load before
   * the server connects, so the server cannot always observe the failure itself.
   */
  Schema.Struct({
    type: Schema.Literal("loadFailed"),
    ...TabKey,
    url: Schema.String,
    code: Schema.Int,
    description: Schema.String,
  }),
  /** Its `<webview>` started or stopped being on screen in a desktop window. */
  Schema.Struct({ type: Schema.Literal("shown"), ...TabKey, shown: Schema.Boolean }),
  /** The person chose Stop on the menu-bar item for this thread's Computer Use. */
  Schema.Struct({ type: Schema.Literal("computerUseStop"), threadId: ThreadId }),
]);
export type DesktopBrowserEvent = typeof DesktopBrowserEvent.Type;

/** A thread whose agent is using an app on this Mac through Computer Use. */
export const ComputerUseActivity = Schema.Struct({
  threadId: ThreadId,
  threadTitle: Schema.String,
  app: Schema.String,
});
export type ComputerUseActivity = typeof ComputerUseActivity.Type;

export const DesktopBrowserCommand = Schema.Union([
  Schema.Struct({ type: Schema.Literal("cdp"), ...TabKey, message: Schema.String }),
  Schema.Struct({ type: Schema.Literal("release"), ...TabKey }),
  Schema.Struct({
    type: Schema.Literal("pointer"),
    ...TabKey,
    phase: Schema.Literals(["move", "click"]),
    x: Schema.Finite,
    y: Schema.Finite,
  }),
  /** The size a streamed viewer asks for; the page takes it only while no desktop window shows it. */
  Schema.Struct({
    type: Schema.Literal("viewerSize"),
    ...TabKey,
    size: Schema.NullOr(Schema.Struct({ width: Schema.Int, height: Schema.Int })),
  }),
  /** Whether an agent turn runs on the thread, so the tabs it uses stay focused between steps. */
  Schema.Struct({
    type: Schema.Literal("turn"),
    threadId: TrimmedNonEmptyString,
    active: Schema.Boolean,
  }),
  /** Every thread using Computer Use now, sent whole on each change; empty when none is. */
  Schema.Struct({
    type: Schema.Literal("computerUse"),
    environmentId: EnvironmentId,
    activity: Schema.Array(ComputerUseActivity),
  }),
]);
export type DesktopBrowserCommand = typeof DesktopBrowserCommand.Type;
