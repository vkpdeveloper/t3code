import { describe, expect, it } from "@effect/vitest";
import type * as Xa11y from "@crowecawcaw/xa11y";

import { makeComputerUse, type ComputerUseWorkerRequest } from "./computerUseWorker.ts";

// Plain objects suffice: the worker only checks these classes with instanceof.
class FakeError {
  readonly message: string;
  constructor(message: string) {
    this.message = message;
  }
}

/** One app, "Google Chrome", with a window holding a Save button that counts its presses. */
const fakeLibrary = () => {
  const pressed: string[] = [];
  const element = (fields: {
    readonly role: string;
    readonly name: string;
    readonly actions?: ReadonlyArray<string>;
    readonly children?: ReadonlyArray<unknown>;
  }) => ({
    value: null,
    checked: null,
    expanded: null,
    focused: false,
    selected: false,
    editable: false,
    enabled: true,
    visible: true,
    active: true,
    actions: fields.actions ?? [],
    ...fields,
    children: () => Promise.resolve(fields.children ?? []),
    press: () => {
      pressed.push(fields.name);
      return Promise.resolve();
    },
    activate: () => Promise.resolve(),
  });
  const contents: unknown[] = [element({ role: "button", name: "Save", actions: ["press"] })];
  const window = element({ role: "window", name: "Inbox", children: contents });
  /** Puts a new button first in the window, so a later snapshot numbers its refs differently. */
  const prependButton = (name: string) =>
    contents.unshift(element({ role: "button", name, actions: ["press"] }));
  const app = {
    name: "Google Chrome",
    pid: 42,
    isForeground: true,
    windows: () => Promise.resolve([window]),
    children: () => Promise.resolve([window]),
  };
  const library = {
    App: {
      byName: (name: string) =>
        name === app.name ? Promise.resolve(app) : Promise.reject(new FakeError(name)),
      byPid: (pid: number) =>
        pid === app.pid ? Promise.resolve(app) : Promise.reject(new FakeError(String(pid))),
      list: () => Promise.resolve([app]),
    },
    screenshot: () => Promise.reject(new FakeError("no display")),
    inputSim: () => {
      throw new FakeError("no input");
    },
    PermissionDeniedError: class extends FakeError {},
    AccessibilityNotEnabledError: class extends FakeError {},
    SelectorNotMatchedError: class extends FakeError {},
    TimeoutError: class extends FakeError {},
    InvalidActionDataError: class extends FakeError {},
    InvalidSelectorError: class extends FakeError {},
    PlatformError: class extends FakeError {},
  };
  return { library: library as unknown as typeof Xa11y, pressed, prependButton };
};

const request = (body: Omit<ComputerUseWorkerRequest, "id">) =>
  ({ ...body, id: 1 }) as ComputerUseWorkerRequest;

describe("computerUseWorker", () => {
  // regression: refs from a snapshot by partial name were lost to acts by that same name
  it("acts on refs from a snapshot taken by part of the app's name", async () => {
    const { library, pressed } = fakeLibrary();
    const { handle } = makeComputerUse(library, "linux");

    const snapshot = await handle(
      request({
        method: "snapshot",
        params: { app: "chrome", threadId: "a", includeImage: false, maxImageSide: 1440 },
      }),
    );
    expect(snapshot).toMatchObject({ ok: true, result: { window: "Inbox" } });
    expect(snapshot.ok && (snapshot.result as { tree: string }).tree).toContain(
      'button "Save" [e2] clickable',
    );

    expect(
      await handle(
        request({
          method: "act",
          params: { app: "chrome", threadId: "a", action: "click", ref: "e2" },
        }),
      ),
    ).toMatchObject({ ok: true, result: { done: 'Pressed button "Save".' } });
    expect(pressed).toEqual(["Save"]);

    expect(
      await handle(
        request({
          method: "act",
          params: { app: "chrome", threadId: "a", action: "click", ref: "e9" },
        }),
      ),
    ).toMatchObject({ ok: false, reason: "staleRef" });
  });

  // regression: a second thread's snapshot renumbered the refs the first thread was acting on
  it("keeps each thread's refs to its own snapshot", async () => {
    const { library, pressed, prependButton } = fakeLibrary();
    const { handle } = makeComputerUse(library, "linux");
    const look = (threadId: string) =>
      handle(
        request({
          method: "snapshot",
          params: { app: "Google Chrome", threadId, includeImage: false, maxImageSide: 1440 },
        }),
      );
    const click = (threadId: string, ref: string) =>
      handle(
        request({
          method: "act",
          params: { app: "Google Chrome", threadId, action: "click", ref },
        }),
      );

    await look("a");
    prependButton("Delete");
    expect(await look("b")).toMatchObject({
      ok: true,
      result: { tree: expect.stringContaining('button "Delete" [e2]') },
    });

    await click("a", "e2");
    await click("b", "e2");
    expect(pressed).toEqual(["Save", "Delete"]);
    expect(await click("c", "e2")).toMatchObject({ ok: false, reason: "staleRef" });
  });

  it("points agents to setup while a Mac permission is missing", async () => {
    const { library, pressed } = fakeLibrary();
    let permissions = { accessibility: false, screenRecording: false };
    const { handle } = makeComputerUse(library, "darwin", () => permissions);
    const snapshot = {
      method: "snapshot",
      params: { app: "chrome", threadId: "a", maxImageSide: 1440 },
    } as const;

    expect(await handle(request(snapshot))).toMatchObject({
      ok: false,
      reason: "permission",
      detail: expect.stringContaining("Settings > Browser > Computer Use"),
    });
    expect(pressed).toEqual([]);

    permissions = { accessibility: true, screenRecording: false };
    expect(await handle(request(snapshot))).toMatchObject({
      ok: true,
      result: { note: expect.stringContaining("Screen & System Audio Recording") },
    });
  });

  it("names the running apps when none matches", async () => {
    const { library } = fakeLibrary();
    const { handle } = makeComputerUse(library, "linux");
    const reply = await handle(
      request({ method: "snapshot", params: { app: "Figma", threadId: "a", maxImageSide: 1440 } }),
    );
    expect(reply).toMatchObject({ ok: false, reason: "appNotFound" });
    expect(!reply.ok && reply.detail).toContain("Google Chrome");
  });
});
