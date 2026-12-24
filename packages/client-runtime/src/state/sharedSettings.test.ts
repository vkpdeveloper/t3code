import { describe, expect, it } from "@effect/vitest";
import { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { DEFAULT_SERVER_SETTINGS } from "@t3tools/contracts/settings";
import type { ProjectGroup } from "./projectGrouping.ts";
import {
  isSettingsConfigPending,
  isSettingsScopeConfigPending,
  type PendingSettingsSave,
  settlePendingSettings,
  withPendingSettings,
} from "./sharedSettings.ts";

const ready = { connection: { phase: "connected" as const }, serverConfig: {} };
const awaitingConfig = { connection: { phase: "connected" as const }, serverConfig: null };
const connecting = { connection: { phase: "connecting" as const }, serverConfig: null };
const offline = { connection: { phase: "offline" as const }, serverConfig: null };

describe("isSettingsConfigPending", () => {
  it("waits while an environment is connecting or its config is arriving, unless one is ready", () => {
    expect(isSettingsConfigPending([offline, connecting])).toBe(true);
    expect(isSettingsConfigPending([awaitingConfig])).toBe(true);
    expect(isSettingsConfigPending([connecting, ready])).toBe(false);
    expect(isSettingsConfigPending([offline])).toBe(false);
  });
});

describe("isSettingsScopeConfigPending", () => {
  const local = EnvironmentId.make("local");
  const remote = EnvironmentId.make("remote");
  const environments = [
    [local, connecting],
    [remote, ready],
  ] as const;
  const projectGroups = [
    { key: "app", members: [{ project: { environmentId: local } }] },
  ] as unknown as ProjectGroup[];

  it("a selected project waits for its own environments even when another is ready", () => {
    expect(
      isSettingsScopeConfigPending(environments, {
        selectedIds: null,
        selectedProjectKey: null,
        projectGroups,
      }),
    ).toBe(false);
    expect(
      isSettingsScopeConfigPending(environments, {
        selectedIds: null,
        selectedProjectKey: "app",
        projectGroups,
      }),
    ).toBe(true);
    expect(
      isSettingsScopeConfigPending(environments, {
        selectedIds: new Set([remote]),
        selectedProjectKey: "app",
        projectGroups,
      }),
    ).toBe(false);
  });
});

describe("withPendingSettings", () => {
  const environmentId = EnvironmentId.make("local");
  const settings = { ...DEFAULT_SERVER_SETTINGS, defaultAutoPull: false };
  const shown = (pending: readonly PendingSettingsSave[], current = settings) =>
    withPendingSettings([{ environmentId, serverConfig: { settings: current } }], pending)[0]!
      .serverConfig.settings.defaultAutoPull;
  const save: PendingSettingsSave = { environmentId, patch: { defaultAutoPull: true } };

  it("shows a save at once, keeps it until the environment's settings change, and undoes a failed one", () => {
    expect(shown([save])).toBe(true);
    expect(shown(settlePendingSettings([save], save))).toBe(false);

    const saved = settlePendingSettings([save], save, {
      settings: { ...settings, defaultAutoPull: true },
      over: settings,
    });
    expect(shown(saved)).toBe(true);
    // Another client turned it off since: the environment's own settings win.
    expect(shown(saved, { ...settings })).toBe(false);
  });
});
