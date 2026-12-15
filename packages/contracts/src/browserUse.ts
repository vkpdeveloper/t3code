import * as Schema from "effect/Schema";

import { PreviewTabId } from "./preview.ts";

/** Chromium browsers whose running window Browser Use can attach to. */
export const BrowserUseBrowserId = Schema.Literals([
  "chrome",
  "chrome-beta",
  "chrome-dev",
  "chrome-canary",
  "chromium",
  "edge",
  "brave",
  "vivaldi",
  "helium",
]);
export type BrowserUseBrowserId = typeof BrowserUseBrowserId.Type;

export const BrowserUseBrowserStatus = Schema.Struct({
  id: BrowserUseBrowserId,
  name: Schema.String,
  running: Schema.Boolean,
  /** The browser listens for remote debugging, turned on at `debuggingUrl`. */
  debugging: Schema.Boolean,
  /** Such as `chrome://inspect/#remote-debugging`. */
  debuggingUrl: Schema.String,
});
export type BrowserUseBrowserStatus = typeof BrowserUseBrowserStatus.Type;

/** `waiting`: the browser is asking the user to allow the connection. */
export const BrowserUseConnection = Schema.Literals(["idle", "waiting", "connected", "declined"]);
export type BrowserUseConnection = typeof BrowserUseConnection.Type;

export const BrowserUseStatusInput = Schema.Struct({});
export type BrowserUseStatusInput = typeof BrowserUseStatusInput.Type;

export const BrowserUseStatus = Schema.Struct({
  /** Installed browsers on the machine that runs T3 Code. */
  browsers: Schema.Array(BrowserUseBrowserStatus),
  /** The one agents use: the saved choice, else the first with remote debugging on. */
  active: Schema.NullOr(BrowserUseBrowserId),
  connection: BrowserUseConnection,
});
export type BrowserUseStatus = typeof BrowserUseStatus.Type;

export const BrowserUseOpenDebuggingInput = Schema.Struct({ browser: BrowserUseBrowserId });
export type BrowserUseOpenDebuggingInput = typeof BrowserUseOpenDebuggingInput.Type;

export const BrowserUseCheckInput = Schema.Struct({});
export type BrowserUseCheckInput = typeof BrowserUseCheckInput.Type;

export const BrowserUseCheckResult = Schema.Struct({
  browserName: Schema.String,
  /** The title of the page the check opened and closed. */
  title: Schema.String,
});
export type BrowserUseCheckResult = typeof BrowserUseCheckResult.Type;

export const BrowserUseErrorReason = Schema.Literals([
  "disabled",
  "noBrowser",
  "notRunning",
  "debuggingOff",
  "waitingForAllow",
  "declined",
  "disconnected",
  "tabNotFound",
  "invalidInput",
  "actionFailed",
  "timeout",
]);
export type BrowserUseErrorReason = typeof BrowserUseErrorReason.Type;

/** `detail` says what the user must do; agents relay it as is. */
export class BrowserUseError extends Schema.TaggedError<BrowserUseError>()("BrowserUseError", {
  reason: BrowserUseErrorReason,
  detail: Schema.String,
}) {
  override get message(): string {
    return this.detail;
  }
}

export const isBrowserUseError = Schema.is(BrowserUseError);

const TabTarget = Schema.optional(PreviewTabId).annotate({
  description: "From browser_use_open or browser_use_tabs. Default: your last tab in this thread.",
});

export const BrowserUseTab = Schema.Struct({
  tabId: PreviewTabId,
  url: Schema.String,
  title: Schema.String,
});
export type BrowserUseTab = typeof BrowserUseTab.Type;

export const BrowserUseTabsResult = Schema.Struct({
  browser: Schema.String,
  tabs: Schema.Array(BrowserUseTab),
  userTabs: Schema.Array(Schema.Struct({ url: Schema.String, title: Schema.String })).annotate({
    description: "The user's own tabs. Read only: open a URL in your own tab to work with it.",
  }),
});
export type BrowserUseTabsResult = typeof BrowserUseTabsResult.Type;

const BoundedUrl = Schema.String.check(Schema.isTrimmed())
  .check(Schema.isNonEmpty())
  .check(Schema.isMaxLength(2048))
  .annotate({ description: "Absolute http(s) URL, or a bare host (https)." });

export const BrowserUseOpenInput = Schema.Struct({
  url: BoundedUrl,
  group: Schema.optional(
    Schema.String.check(Schema.isTrimmed())
      .check(Schema.isNonEmpty())
      .check(Schema.isMaxLength(32))
      .annotate({
        description:
          "Name for this thread's tab group in the user's browser: 1 to 3 words saying what you are doing, such as 'Gmail cleanup'. Give it on the thread's first open; a new name renames the group.",
      }),
  ),
});
export type BrowserUseOpenInput = typeof BrowserUseOpenInput.Type;

export const BrowserUseNavigateInput = Schema.Struct({ tabId: TabTarget, url: BoundedUrl });
export type BrowserUseNavigateInput = typeof BrowserUseNavigateInput.Type;

export const BrowserUseSnapshotInput = Schema.Struct({
  tabId: TabTarget,
  includeImage: Schema.optional(
    Schema.Boolean.annotate({ description: "Default false. True only to see the page." }),
  ),
});
export type BrowserUseSnapshotInput = typeof BrowserUseSnapshotInput.Type;

export const BrowserUseSnapshotResult = Schema.Struct({
  ...BrowserUseTab.fields,
  loading: Schema.Boolean,
  accessibilityTree: Schema.String,
  screenshot: Schema.optional(
    Schema.Struct({
      mimeType: Schema.Literal("image/png"),
      data: Schema.String,
      width: Schema.Int,
      height: Schema.Int,
    }),
  ),
});
export type BrowserUseSnapshotResult = typeof BrowserUseSnapshotResult.Type;

export const BrowserUseActResult = Schema.Struct({
  ...BrowserUseTab.fields,
  selected: Schema.optional(Schema.Array(Schema.String)),
  /** Tabs the page opened during the action, now yours too. */
  opened: Schema.optional(Schema.Array(BrowserUseTab)),
});
export type BrowserUseActResult = typeof BrowserUseActResult.Type;

export const BrowserUseEvaluateResult = Schema.Struct({
  value: Schema.Unknown.annotate({
    description: "The JSON-serializable value the expression produced, or null.",
  }),
});
export type BrowserUseEvaluateResult = typeof BrowserUseEvaluateResult.Type;

export const BrowserUseCloseInput = Schema.Struct({ tabId: TabTarget });
export type BrowserUseCloseInput = typeof BrowserUseCloseInput.Type;

export const BrowserUseCloseResult = Schema.Struct({ closed: PreviewTabId });
export type BrowserUseCloseResult = typeof BrowserUseCloseResult.Type;
