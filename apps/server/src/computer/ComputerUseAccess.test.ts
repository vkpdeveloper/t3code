import * as NodeServices from "@effect/platform-node/NodeServices";
import { expect, it } from "@effect/vitest";
import { type ComputerUseApp, ThreadId } from "@t3tools/contracts";
import * as HostProcess from "@t3tools/shared/HostProcess";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";

import type * as McpClientInput from "../mcp/McpClientInput.ts";
import * as ComputerUseAccess from "./ComputerUseAccess.ts";

const app = (name: string, pid: number): ComputerUseApp => ({ name, pid, foreground: false });

it.each([
  [{ name: "1Password 7", bundlePath: null, bundleId: null }, "1Password"],
  // macOS shows Keychain Access by a localized name; its bundle keeps the English one.
  [
    {
      name: "Schlüsselbundverwaltung",
      bundlePath: "/System/Applications/Utilities/Keychain Access.app",
      bundleId: null,
    },
    "Keychain Access",
  ],
  [
    { name: "Vault", bundlePath: "/Applications/Vault.app", bundleId: "com.bitwarden.desktop" },
    "Bitwarden",
  ],
  [{ name: "Code", bundlePath: "/Applications/T3 Code.app", bundleId: null }, "T3 Code"],
  [
    { name: "Electron", bundlePath: "/dev/Electron.app", bundleId: "com.github.Electron" },
    "T3 Code",
  ],
  [{ name: "Password Generator", bundlePath: null, bundleId: null }, undefined],
  [
    { name: "Figma", bundlePath: "/Applications/Figma.app", bundleId: "com.figma.Desktop" },
    undefined,
  ],
] as const)("blocks %o as %s", (identity, blocked) => {
  expect(ComputerUseAccess.blockedApp(identity, "/dev/Electron.app")).toBe(blocked);
});

it("finds an app by pid, then exact name, then part of a name", () => {
  const apps = [app("Sticky Notes", 10), app("Notes", 11), app("Google Chrome", 12)];
  expect(ComputerUseAccess.findApp(apps, "12")?.name).toBe("Google Chrome");
  expect(ComputerUseAccess.findApp(apps, " notes ")?.name).toBe("Notes");
  expect(ComputerUseAccess.findApp(apps, "chrome")?.name).toBe("Google Chrome");
  expect(ComputerUseAccess.findApp(apps, "13")).toBeUndefined();
});

it("reads each process's outermost app bundle from ps", () => {
  const paths = ComputerUseAccess.bundlePathsFromPs(
    [
      "  412 /System/Applications/Utilities/Keychain Access.app/Contents/MacOS/Keychain Access",
      " 9071 /Applications/1Password.app/Contents/Library/LoginItems/1Password Helper.app/Contents/MacOS/1Password Helper",
      "   88 /usr/libexec/trustd",
    ].join("\n"),
  );
  expect([...paths]).toEqual([
    [412, "/System/Applications/Utilities/Keychain Access.app"],
    [9071, "/Applications/1Password.app"],
  ]);
});

it.effect("asks once per app per thread, and never for a blocked app", () =>
  Effect.gen(function* () {
    const access = yield* ComputerUseAccess.ComputerUseAccess;
    const design = ThreadId.make("thread-design");
    const notes = ThreadId.make("thread-notes");
    const apps = [app("Figma", 20), app("1Password", 21)];
    const asked: Array<string> = [];
    const answering =
      (answer: McpClientInput.Approval): ComputerUseAccess.ComputerUseAdmission["ask"] =>
      ({ message }) =>
        Effect.sync(() => {
          asked.push(message);
          return answer;
        });
    const admit = (threadId: ThreadId, target: string, answer: McpClientInput.Approval) =>
      access.admit({ threadId, target, apps, ask: answering(answer) }).pipe(
        Effect.map((admitted) => admitted.name),
        Effect.catchTags({ ComputerUseError: (error) => Effect.succeed(error.reason) }),
      );

    expect(yield* admit(design, "figma", "declined")).toBe("notAllowed");
    expect(yield* admit(design, "figma", "asked")).toBe("notAllowed");
    expect(yield* admit(design, "figma", "unavailable")).toBe("notAllowed");
    expect(yield* admit(design, "20", "accepted")).toBe("Figma");
    expect(yield* admit(design, "Figma", "declined")).toBe("Figma");
    expect(yield* admit(notes, "Figma", "declined")).toBe("notAllowed");
    expect(yield* admit(design, "1password", "accepted")).toBe("blocked");
    expect(yield* admit(design, "Sketch", "accepted")).toBe("appNotFound");
    expect(asked).toEqual(Array(5).fill("Let the agent see and use Figma?"));
  }).pipe(
    Effect.provide(ComputerUseAccess.layer.pipe(Layer.provide(NodeServices.layer))),
    Effect.provideService(HostProcess.Platform, "linux"),
  ),
);
