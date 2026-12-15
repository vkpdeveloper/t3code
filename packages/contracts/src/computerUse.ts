import * as Effect from "effect/Effect";
import * as Schema from "effect/Schema";

const AppTarget = Schema.String.check(Schema.isMinLength(1), Schema.isMaxLength(256)).annotate({
  description: "App name or pid from `computer_apps`, such as 'Safari' or '4182'.",
});

const Ref = Schema.String.check(Schema.isPattern(/^e\d+$/)).annotate({
  description: "Element ref from the latest `computer_snapshot` of this app, such as 'e12'.",
});

const Coordinate = Schema.Number.check(Schema.isFinite()).annotate({
  description: "Pixels in the latest screenshot of this app. Pass `x` and `y` together.",
});

export const ComputerUseApp = Schema.Struct({
  name: Schema.String,
  pid: Schema.NullOr(Schema.Int),
  foreground: Schema.Boolean,
  /** A password manager or T3 Code itself, which Computer Use may not use. */
  blocked: Schema.optional(Schema.Boolean),
});
export type ComputerUseApp = typeof ComputerUseApp.Type;

export const ComputerUseAppsInput = Schema.Struct({
  query: Schema.optional(
    Schema.String.check(Schema.isMaxLength(128)).annotate({
      description: "Only apps whose name contains this, ignoring case.",
    }),
  ),
});
export type ComputerUseAppsInput = typeof ComputerUseAppsInput.Type;

export const ComputerUseAppsResult = Schema.Struct({ apps: Schema.Array(ComputerUseApp) });
export type ComputerUseAppsResult = typeof ComputerUseAppsResult.Type;

export const ComputerUseSnapshotInput = Schema.Struct({
  app: AppTarget,
  window: Schema.optional(
    Schema.String.check(Schema.isMaxLength(256)).annotate({
      description: "Part of a window title. Default: the app's active window.",
    }),
  ),
  includeImage: Schema.optional(
    Schema.Boolean.annotate({
      description:
        "Default true. False returns only the element tree, which is faster and smaller.",
    }),
  ),
});
export type ComputerUseSnapshotInput = typeof ComputerUseSnapshotInput.Type;

export const ComputerUseScreenshot = Schema.Struct({
  mimeType: Schema.Literal("image/jpeg"),
  data: Schema.String,
  width: Schema.Int,
  height: Schema.Int,
});

export const ComputerUseSnapshotResult = Schema.Struct({
  app: ComputerUseApp,
  window: Schema.String,
  windows: Schema.Array(Schema.String),
  tree: Schema.String,
  truncated: Schema.Boolean,
  note: Schema.optional(Schema.String),
  screenshot: Schema.optional(ComputerUseScreenshot),
});
export type ComputerUseSnapshotResult = typeof ComputerUseSnapshotResult.Type;

const COMPUTER_USE_ACTIONS = [
  "click",
  "type",
  "set_value",
  "press",
  "scroll",
  "drag",
  "hover",
  "perform",
  "wait",
  "activate",
] as const;

export const ComputerUseActInput = Schema.Struct({
  app: AppTarget,
  action: Schema.Literals(COMPUTER_USE_ACTIONS),
  ref: Schema.optional(Ref),
  x: Schema.optional(Coordinate),
  y: Schema.optional(Coordinate),
  toRef: Schema.optional(Ref),
  toX: Schema.optional(Coordinate),
  toY: Schema.optional(Coordinate),
  text: Schema.optional(
    Schema.String.check(Schema.isMaxLength(20_000)).annotate({
      description: "type: the text to type. wait: text an element's name or value contains.",
    }),
  ),
  value: Schema.optional(Schema.String.check(Schema.isMaxLength(20_000))),
  key: Schema.optional(
    Schema.String.check(Schema.isMaxLength(32)).annotate({
      description: "press: one key, such as 'Enter', 'Escape', 'Tab', 'ArrowDown', 'F5' or 'a'.",
    }),
  ),
  modifiers: Schema.optional(Schema.Array(Schema.Literals(["Shift", "Ctrl", "Alt", "Meta"]))),
  button: Schema.optional(Schema.Literals(["left", "right", "middle"])),
  clickCount: Schema.optional(Schema.Int.check(Schema.isBetween({ minimum: 1, maximum: 3 }))),
  deltaX: Schema.optional(Schema.Number.check(Schema.isFinite())),
  deltaY: Schema.optional(
    Schema.Number.check(Schema.isFinite()).annotate({
      description: "Lines, like mouse wheel notches. Positive scrolls down.",
    }),
  ),
  name: Schema.optional(
    Schema.String.check(Schema.isMaxLength(64)).annotate({
      description:
        "perform: an action the ref lists, such as 'show_menu', 'expand', 'toggle' or 'scroll_into_view'.",
    }),
  ),
  role: Schema.optional(
    Schema.String.check(Schema.isPattern(/^[a-z_]+$/)).annotate({
      description:
        "wait: only elements with this role from the tree, such as 'button' or 'dialog'.",
    }),
  ),
  gone: Schema.optional(
    Schema.Boolean.annotate({ description: "wait: until it disappears instead of appears." }),
  ),
  seconds: Schema.optional(
    Schema.Number.check(Schema.isGreaterThan(0)).annotate({
      description: "wait: how long, default 10, at most 20. Wait again to wait longer.",
    }),
  ),
});
export type ComputerUseActInput = typeof ComputerUseActInput.Type;

export const ComputerUseActResult = Schema.Struct({
  done: Schema.String,
  changes: Schema.optional(
    Schema.String.annotate({
      description:
        "How the window's tree changed since the last snapshot or act: + added, - removed, ~ changed, each with its ref.",
    }),
  ),
});
export type ComputerUseActResult = typeof ComputerUseActResult.Type;

export const ComputerUseErrorReason = Schema.Literals([
  "disabled",
  "unavailable",
  "permission",
  "appNotFound",
  "staleRef",
  "invalidInput",
  "actionFailed",
  "timeout",
  "blocked",
  "notAllowed",
]);
export type ComputerUseErrorReason = typeof ComputerUseErrorReason.Type;

export class ComputerUseError extends Schema.TaggedError<ComputerUseError>()("ComputerUseError", {
  reason: ComputerUseErrorReason,
  detail: Schema.String,
}) {
  override get message(): string {
    return this.detail;
  }
}

export const ComputerUsePermission = Schema.Literals(["accessibility", "screen-recording"]);
export type ComputerUsePermission = typeof ComputerUsePermission.Type;

export const ComputerUseStatusInput = Schema.Struct({});
export type ComputerUseStatusInput = typeof ComputerUseStatusInput.Type;

/** The app macOS grants Computer Use's permissions to: the one that started the server. */
export const ComputerUseResponsibleApp = Schema.Struct({
  /** As System Settings lists it, such as "Terminal", or the server binary under launchd. */
  name: Schema.String,
  isT3Code: Schema.Boolean,
});
export type ComputerUseResponsibleApp = typeof ComputerUseResponsibleApp.Type;

export const ComputerUseStatus = Schema.Struct({
  /** Computer Use runs only on a Mac. */
  supported: Schema.Boolean,
  /** Null when the server could not read it. */
  accessibility: Schema.NullOr(Schema.Boolean),
  screenRecording: Schema.NullOr(Schema.Boolean),
  /** Null when unknown, including from servers older than this field. */
  responsibleApp: Schema.NullOr(ComputerUseResponsibleApp).pipe(
    Schema.withDecodingDefault(Effect.succeed(null)),
  ),
});
export type ComputerUseStatus = typeof ComputerUseStatus.Type;

export const ComputerUseOpenSettingsInput = Schema.Struct({ permission: ComputerUsePermission });
export type ComputerUseOpenSettingsInput = typeof ComputerUseOpenSettingsInput.Type;
