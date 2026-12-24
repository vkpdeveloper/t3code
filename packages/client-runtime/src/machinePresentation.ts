import type { MachineSnapshot } from "@t3tools/contracts/machineAgent";
import { formatDuration } from "@t3tools/shared/usageLimitsCopy";
import { msg, type M } from "gt-i18n";

import type { MachineEntry } from "./state/machines.ts";

/** A connection phase the apps' status dots already color. */
export type MachineDotState = "connected" | "connecting" | "offline" | "unsupported";

/** The live sample, while the machine answers and its agent reports. */
export function machineSnapshot(entry: MachineEntry): MachineSnapshot | null {
  return entry.reachable && entry.card?.status === "online" ? entry.card.snapshot : null;
}

export function machineDotState(entry: MachineEntry): MachineDotState {
  if (!entry.reachable) return "offline";
  // An environment that answers is online even when its agent does not report.
  if (entry.kind === "environment" || entry.card === null) return "connected";
  switch (entry.card.status) {
    case "online":
      return "connected";
    case "connecting":
    case "installing":
      return "connecting";
    case "offline":
      return "offline";
    case "unsupported":
      return "unsupported";
  }
}

const clampFraction = (fraction: number) => Math.max(0, Math.min(1, fraction));

export const percentOf = (fraction: number) => Math.round(clampFraction(fraction) * 100);

/** The one-minute average, which a glance reads better than the latest few seconds. */
export function cpuFraction(snapshot: MachineSnapshot): number | null {
  return snapshot.cpu.utilization1m ?? snapshot.cpu.utilization;
}

export function memoryUsedBytes(snapshot: MachineSnapshot): number {
  return Math.max(0, snapshot.memory.totalBytes - snapshot.memory.availableBytes);
}

export function memoryFraction(snapshot: MachineSnapshot): number | null {
  return snapshot.memory.totalBytes > 0
    ? memoryUsedBytes(snapshot) / snapshot.memory.totalBytes
    : null;
}

export function uptimeLabel(snapshot: MachineSnapshot, resolve: M): string {
  return resolve(msg`Up ${{ duration: formatDuration(snapshot.uptimeSeconds * 1000, resolve) }}`);
}

/** Why a machine shows no live data. */
export function machineStatusLabel(entry: MachineEntry, resolve: M): string {
  if (!entry.reachable) return entry.error ?? resolve(msg("Offline"));
  switch (entry.card?.status) {
    case undefined:
    case "online":
      return resolve(msg("Online"));
    case "installing":
      return resolve(msg("Installing the machine agent…"));
    case "connecting":
      return resolve(msg("Connecting…"));
    case "unsupported":
      return entry.card.error ?? resolve(msg("Not supported"));
    case "offline":
      // A connected environment whose agent stopped is still online.
      return entry.kind === "environment"
        ? resolve(msg("Online"))
        : (entry.card.error ?? resolve(msg("Offline")));
  }
}

/** OS and uptime while it reports, or why it does not; and the environment it is relayed through. */
export function machineSummary(entry: MachineEntry, resolve: M): string {
  const snapshot = machineSnapshot(entry);
  const parts =
    snapshot === null
      ? [machineStatusLabel(entry, resolve)]
      : [
          entry.kind === "ssh" ? "SSH" : null,
          entry.card?.osName ?? null,
          uptimeLabel(snapshot, resolve),
        ].filter((part) => part !== null);
  if (entry.via !== null) parts.push(resolve(msg`via ${{ name: entry.via.label }}`));
  return parts.join(" · ");
}
