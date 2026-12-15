import * as Schema from "effect/Schema";

import { TrimmedNonEmptyString } from "./baseSchemas.ts";

/** Chromium browsers Browser Use can start headless from a copy of one of their profiles. */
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

export const BrowserUseProfileSelection = Schema.Struct({
  browser: BrowserUseBrowserId,
  /** The profile's folder in the browser's user data folder, such as `Default` or `Profile 2`. */
  profile: TrimmedNonEmptyString.check(Schema.isMaxLength(128)),
});
export type BrowserUseProfileSelection = typeof BrowserUseProfileSelection.Type;

export const BrowserUseProfileOption = Schema.Struct({
  ...BrowserUseProfileSelection.fields,
  browserName: Schema.String,
  /** The name the browser shows for the profile. */
  name: Schema.String,
  email: Schema.optional(Schema.String),
});
export type BrowserUseProfileOption = typeof BrowserUseProfileOption.Type;

export const BrowserUseProfilesInput = Schema.Struct({});
export type BrowserUseProfilesInput = typeof BrowserUseProfilesInput.Type;

export const BrowserUseProfilesResult = Schema.Struct({
  profiles: Schema.Array(BrowserUseProfileOption),
  /** The profile Browser Use runs: the saved choice while it exists, else the browser's last used one. */
  active: Schema.NullOr(BrowserUseProfileSelection),
});
export type BrowserUseProfilesResult = typeof BrowserUseProfilesResult.Type;

export const sameBrowserUseProfile = (
  left: BrowserUseProfileSelection | null | undefined,
  right: BrowserUseProfileSelection | null | undefined,
) =>
  left !== null &&
  left !== undefined &&
  right !== null &&
  right !== undefined &&
  left.browser === right.browser &&
  left.profile === right.profile;
