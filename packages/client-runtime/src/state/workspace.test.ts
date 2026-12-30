import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { describe, expect, it } from "vite-plus/test";

import {
  leftOutEnvironmentIds,
  offlineEnvironmentIds,
  projectWorkspaceState,
  type WorkspaceEnvironment,
  workspaceConnectionStatusPresentation,
} from "./workspace.ts";

function machine(id: string, overrides: Partial<WorkspaceEnvironment>): WorkspaceEnvironment {
  return {
    environmentId: id as EnvironmentId,
    environmentLabel: id,
    displayUrl: id,
    isRelayManaged: false,
    isEnabled: true,
    isPinned: false,
    connectionState: "connecting",
    connectionError: null,
    connectionErrorTraceId: null,
    ...overrides,
  };
}

describe("leftOutEnvironmentIds", () => {
  const laptop = machine("laptop", { isExpectedOffline: true });

  it("leaves out an expected-offline machine next to one that can connect", () => {
    expect(
      leftOutEnvironmentIds([laptop, machine("server", { connectionState: "connected" })]),
    ).toEqual(new Set([laptop.environmentId]));
  });

  it("keeps an expected-offline machine when the other one awaits approval", () => {
    const pending = machine("server", { connectionState: "reconnecting", awaitingApproval: true });
    expect(leftOutEnvironmentIds([laptop, pending])).toEqual(new Set());
  });
});

describe("offlineEnvironmentIds", () => {
  it("counts a reconnecting machine only once it is unreachable, and never a pending approval", () => {
    const retrying = machine("retrying", {
      connectionState: "reconnecting",
      connectionError: "refused",
    });
    const pending = machine("pending", { connectionState: "error", awaitingApproval: true });
    const switchedOff = machine("off", { connectionState: "error", isEnabled: false });
    const environments = [retrying, pending, switchedOff];
    expect(offlineEnvironmentIds(environments, new Set())).toEqual(new Set());
    expect(
      offlineEnvironmentIds(environments, new Set(environments.map((e) => e.environmentId))),
    ).toEqual(new Set([retrying.environmentId]));
  });
});

describe("workspaceConnectionStatusPresentation", () => {
  it("reports a connected machine's sync only while the list waits for it", () => {
    const state = projectWorkspaceState({
      isReady: true,
      networkStatus: "online",
      environments: [machine("server", { connectionState: "connected" })],
      shellSummary: { hasSnapshot: true, hasSynchronizingShell: true, firstError: null },
      hasSyncingConnectedEnvironment: true,
    });
    const status = (quietSync: boolean) =>
      workspaceConnectionStatusPresentation(state, undefined, false, quietSync);
    expect(status(false)?.label).toBe("Syncing threads...");
    expect(status(true)).toBeNull();
  });
});
