import { describe, expect, it } from "@effect/vitest";

import { findResponsibleApp, parseProcessTable } from "./responsibleApp.ts";

const T3_CODE = "/Applications/T3 Code.app/Contents/MacOS/T3 Code";
const VS_CODE = "/Applications/Visual Studio Code.app";
const TERMINAL = "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal";
const SERVICE_T3 = "/Users/me/.t3/runtime/versions/1.4.0/t3";

/** `ps -A -o pid=,ppid=,comm=` as macOS prints it; the server is always pid 900. */
const table = (...rows: ReadonlyArray<readonly [number, number, string]>) =>
  parseProcessTable(
    [
      "    1     0 /sbin/launchd",
      ...rows.map(([pid, ppid, comm]) => `${pid} ${ppid} ${comm}`),
    ].join("\n"),
  );

describe("findResponsibleApp", () => {
  it.each([
    {
      started: "by the desktop app",
      processes: table([500, 1, T3_CODE], [900, 500, T3_CODE]),
      executable: T3_CODE,
      app: { name: "T3 Code", isT3Code: true },
    },
    {
      started: "from Terminal",
      processes: table(
        [300, 1, TERMINAL],
        [310, 300, "login"],
        [320, 310, "-zsh"],
        [900, 320, "node"],
      ),
      executable: "/opt/homebrew/bin/node",
      app: { name: "Terminal", isT3Code: false },
    },
    {
      started: "from nested shells in an editor's terminal",
      processes: table(
        [400, 1, `${VS_CODE}/Contents/MacOS/Electron`],
        [
          410,
          400,
          `${VS_CODE}/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin)`,
        ],
        [420, 410, "/bin/zsh"],
        [430, 420, "bash"],
        [900, 430, "node"],
      ),
      executable: "/usr/local/bin/node",
      app: { name: "Visual Studio Code", isT3Code: false },
    },
    {
      started: "from the desktop app's own terminal",
      processes: table([500, 1, T3_CODE], [510, 500, "-zsh"], [900, 510, SERVICE_T3]),
      executable: SERVICE_T3,
      app: { name: "T3 Code", isT3Code: false },
    },
    {
      started: "by launchd",
      processes: table([800, 1, SERVICE_T3], [900, 800, SERVICE_T3]),
      executable: SERVICE_T3,
      app: { name: "t3", isT3Code: false },
    },
  ])("names the app macOS asks about when started $started", ({ processes, executable, app }) => {
    expect(findResponsibleApp(processes, 900, executable)).toEqual(app);
  });

  it("knows no app when a parent left the table", () => {
    expect(findResponsibleApp(table([900, 320, "node"]), 900, "/usr/local/bin/node")).toBeNull();
  });
});
