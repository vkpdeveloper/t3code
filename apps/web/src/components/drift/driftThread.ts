import type { EnvironmentThreadShell } from "@t3tools/client-runtime/state/models";
import { EnvironmentId, ThreadId } from "@t3tools/contracts";
import * as Schema from "effect/Schema";

/** Today's Drift thread on this device. Each day's requests land in one thread there. */
const DriftThreadPointer = Schema.Struct({
  environmentId: EnvironmentId,
  threadId: ThreadId,
  day: Schema.String,
});
export type DriftThreadPointer = typeof DriftThreadPointer.Type;

const STORAGE_KEY = "t3code:drift:thread:v1";
const decodePointer = Schema.decodeUnknownOption(Schema.fromJsonString(DriftThreadPointer));

/** The local calendar day, so a new thread starts at the user's midnight. */
export function driftDay(date: Date): string {
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

/** The remembered thread, while it is today's, on this environment, and still in use. */
export function reusableDriftThread(
  pointer: DriftThreadPointer | null,
  environmentId: EnvironmentId,
  shell: Pick<EnvironmentThreadShell, "archivedAt" | "deletedAt"> | null,
  now: Date,
): ThreadId | null {
  if (pointer === null || pointer.environmentId !== environmentId) return null;
  if (pointer.day !== driftDay(now)) return null;
  if (shell === null || shell.archivedAt !== null || shell.deletedAt !== null) return null;
  return pointer.threadId;
}

export function readDriftThreadPointer(): DriftThreadPointer | null {
  const raw = localStorage.getItem(STORAGE_KEY);
  if (raw === null) return null;
  const decoded = decodePointer(raw);
  return decoded._tag === "Some" ? decoded.value : null;
}

export function writeDriftThreadPointer(pointer: DriftThreadPointer): void {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(pointer));
}
