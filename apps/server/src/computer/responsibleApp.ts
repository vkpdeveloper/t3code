// oxlint-disable effecttsgo/node-builtin-import -- also runs in the Computer Use worker, outside any Effect runtime.
import * as NodeChildProcess from "node:child_process";

import type { ComputerUseResponsibleApp } from "@t3tools/contracts";

interface ProcessEntry {
  readonly ppid: number;
  readonly command: string;
}

/** Reads `ps -A -o pid=,ppid=,comm=`, where macOS prints a command as its full path. */
export function parseProcessTable(output: string): ReadonlyMap<number, ProcessEntry> {
  const processes = new Map<number, ProcessEntry>();
  for (const line of output.split("\n")) {
    const match = /^\s*(\d+)\s+(\d+)\s+(.*\S)\s*$/.exec(line);
    if (match) processes.set(Number(match[1]), { ppid: Number(match[2]), command: match[3]! });
  }
  return processes;
}

/** `/Applications/Visual Studio Code.app` for a helper nested anywhere inside it. */
const outermostBundle = (path: string) => /^\/.*?\.app(?=\/|$)/.exec(path)?.[0];

const baseName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

/**
 * The app macOS asks about for Accessibility and Screen Recording: the outermost app bundle
 * that started this process, or this process's own binary when launchd started it directly.
 * Its bundle file name is what System Settings lists (VS Code's CFBundleName is only "Code").
 */
export function findResponsibleApp(
  processes: ReadonlyMap<number, ProcessEntry>,
  pid: number,
  executable: string,
): ComputerUseResponsibleApp | null {
  let bundle: string | undefined;
  const visited = new Set<number>();
  // launchd is pid 1; a missing parent means the table changed while ps read it.
  for (let current = pid; current > 1;) {
    const entry = processes.get(current);
    if (entry === undefined || visited.has(current)) return null;
    visited.add(current);
    bundle = outermostBundle(entry.command) ?? bundle;
    current = entry.ppid;
  }
  if (bundle === undefined) return { name: baseName(executable), isT3Code: false };
  return {
    name: baseName(bundle).slice(0, -".app".length),
    isT3Code: outermostBundle(executable) === bundle,
  };
}

const PS_ARGS = ["-A", "-o", "pid=,ppid=,comm="];
const PS_OPTIONS = { encoding: "utf8", timeout: 5_000, maxBuffer: 16 * 1024 * 1024 } as const;

export const readResponsibleApp = (pid: number, executable: string) =>
  new Promise<ComputerUseResponsibleApp | null>((resolve) => {
    NodeChildProcess.execFile("ps", PS_ARGS, PS_OPTIONS, (error, stdout) =>
      resolve(error ? null : findResponsibleApp(parseProcessTable(stdout), pid, executable)),
    );
  });

export const readResponsibleAppSync = (pid: number, executable: string) => {
  try {
    const output = NodeChildProcess.execFileSync("ps", PS_ARGS, PS_OPTIONS);
    return findResponsibleApp(parseProcessTable(output), pid, executable);
  } catch {
    return null;
  }
};
