import { describe, expect, it } from "@effect/vitest";
import type * as Xa11y from "@crowecawcaw/xa11y";

import type { ComputerUseActInput } from "@t3tools/contracts";

import { makeComputerUse, type ComputerUseWorkerRequest } from "./computerUseWorker.ts";

// Plain objects suffice: the worker only checks these classes with instanceof.
class FakeError {
  readonly message: string;
  constructor(message: string) {
    this.message = message;
  }
}

interface FakeFields {
  readonly role: string;
  readonly name: string;
  readonly actions?: ReadonlyArray<string>;
  readonly children?: Array<FakeElement>;
  readonly raw?: Record<string, unknown>;
  readonly bounds?: Xa11y.Rect;
  readonly numericValue?: number;
  readonly minValue?: number;
  readonly maxValue?: number;
}
interface FakeElement {
  parentElement: FakeElement | null;
  numericValue: number | null;
  name: string;
}

/**
 * One app, "Google Chrome", whose window holds a scrolling list with a Save button that counts
 * its presses, a scroll bar, and a status line.
 */
const fakeLibrary = () => {
  const pressed: string[] = [];
  /** What the app does when a button is pressed, by the button's name. */
  const onPress = new Map<string, () => void>();
  const activated: string[] = [];
  const realInput: string[] = [];
  const element = (fields: FakeFields): FakeElement => {
    const node = {
      value: null,
      checked: null,
      expanded: null,
      focused: false,
      selected: false,
      editable: false,
      enabled: true,
      visible: true,
      active: true,
      raw: {},
      bounds: null,
      minValue: null,
      maxValue: null,
      actions: fields.actions ?? [],
      ...fields,
      numericValue: fields.numericValue ?? null,
      parentElement: null as FakeElement | null,
      children: () => Promise.resolve(fields.children ?? []),
      parent: () => Promise.resolve(node.parentElement),
      focus: () => Promise.resolve(),
      press: () => {
        pressed.push(fields.name);
        onPress.get(fields.name)?.();
        return Promise.resolve();
      },
      activate: () => {
        activated.push(fields.name);
        return Promise.resolve();
      },
      setNumericValue: (value: number) => {
        node.numericValue = value;
        return Promise.resolve();
      },
    };
    for (const child of fields.children ?? []) child.parentElement = node;
    return node;
  };
  const items = [element({ role: "button", name: "Save", actions: ["press"] })];
  const list = element({
    role: "group",
    name: "",
    bounds: { x: 0, y: 0, width: 280, height: 1000 },
    children: items,
  });
  const scrollBar = element({
    role: "scroll_bar",
    name: "",
    bounds: { x: 280, y: 0, width: 20, height: 200 },
    numericValue: 0,
    minValue: 0,
    maxValue: 1,
  });
  const scrollArea = element({
    role: "group",
    name: "",
    raw: { ax_role: "AXScrollArea" },
    bounds: { x: 0, y: 0, width: 300, height: 200 },
    children: [list, scrollBar],
  });
  const status = element({ role: "static_text", name: "Unsaved" });
  const window = element({ role: "window", name: "Inbox", children: [scrollArea, status] });
  /** Puts a new button first in the list, so a later snapshot numbers its refs differently. */
  const prependButton = (name: string) => {
    const button = element({ role: "button", name, actions: ["press"] });
    button.parentElement = list;
    items.unshift(button);
  };
  const app = {
    name: "Google Chrome",
    pid: 42,
    isForeground: true,
    windows: () => Promise.resolve([window]),
    children: () => Promise.resolve([window]),
  };
  const recordInput =
    (kind: string) =>
    (...args: ReadonlyArray<unknown>) => {
      realInput.push(`${kind} ${args.map((arg) => JSON.stringify(arg) ?? "").join(" ")}`.trim());
      return Promise.resolve();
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
    inputSim: () => ({
      moveTo: () => recordInput("moveTo")(),
      press: recordInput("press"),
      chord: recordInput("chord"),
      typeText: recordInput("typeText"),
      scroll: (_target: unknown, dx: number, dy: number) => recordInput("scroll")(dx, dy),
    }),
    PermissionDeniedError: class extends FakeError {},
    AccessibilityNotEnabledError: class extends FakeError {},
    SelectorNotMatchedError: class extends FakeError {},
    TimeoutError: class extends FakeError {},
    InvalidActionDataError: class extends FakeError {},
    InvalidSelectorError: class extends FakeError {},
    PlatformError: class extends FakeError {},
  };
  return {
    library: library as unknown as typeof Xa11y,
    pressed,
    activated,
    realInput,
    scrollBar,
    status,
    onPress,
    prependButton,
  };
};

/** Native Mac input that records what it posts, with idle time the test sets. */
const fakeMacInput = () => {
  const posted: string[] = [];
  const input = {
    idleSeconds: (): number | null => 60,
    typeText: (pid: number, text: string) => {
      posted.push(`${pid}: ${text}`);
      return true;
    },
    pressKey: (pid: number, key: string, modifiers: ReadonlyArray<string>) => {
      posted.push(`${pid}: ${[...modifiers, key].join("+")}`);
      return true;
    },
    exposeAccessibility: () => false,
  };
  return { input, posted };
};

const fakeClock = () => {
  const clock = {
    time: 0,
    now: () => clock.time,
    sleep: (ms: number) => {
      clock.time += ms;
      return Promise.resolve();
    },
  };
  return clock;
};

const request = (body: Omit<ComputerUseWorkerRequest, "id">) =>
  ({ ...body, id: 1 }) as ComputerUseWorkerRequest;

const MAC_GRANTED = () => ({ accessibility: true, screenRecording: true });

const actor = (handle: ReturnType<typeof makeComputerUse>["handle"]) => ({
  look: (threadId: string) =>
    handle(
      request({
        method: "snapshot",
        params: { app: "chrome", threadId, includeImage: false, maxImageSide: 1440 },
      }),
    ),
  act: (threadId: string, params: Omit<ComputerUseActInput, "app">) =>
    handle(request({ method: "act", params: { app: "chrome", threadId, ...params } })),
});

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

  // regression: refs renumbered on every read, so a ref from before an act could name another element
  it("returns what an action changed and keeps refs on the elements they named", async () => {
    const { library, pressed, status, onPress, prependButton } = fakeLibrary();
    const { look, act } = actor(
      makeComputerUse(library, "linux", undefined, undefined, undefined, fakeClock()).handle,
    );
    onPress.set("Save", () => {
      status.name = "Saved";
      prependButton("Undo");
    });
    await look("a");

    expect(await act("a", { action: "click", ref: "e2" })).toMatchObject({
      ok: true,
      result: {
        done: 'Pressed button "Save".',
        changes: '+ button "Undo" [e5] clickable\n~ static_text "Saved" [e4]',
      },
    });
    onPress.delete("Save");
    await act("a", { action: "click", ref: "e2" });
    await act("a", { action: "click", ref: "e5" });
    expect(pressed).toEqual(["Save", "Save", "Undo"]);
  });

  it("types, presses keys and scrolls on macOS without the user's mouse, keyboard or focus", async () => {
    const { library, activated, realInput, scrollBar } = fakeLibrary();
    const mac = fakeMacInput();
    const { look, act } = actor(
      makeComputerUse(library, "darwin", MAC_GRANTED, undefined, mac.input, fakeClock()).handle,
    );
    await look("a");

    expect(await act("a", { action: "type", text: "hello" })).toMatchObject({ ok: true });
    expect(await act("a", { action: "press", key: "a", modifiers: ["Meta"] })).toMatchObject({
      ok: true,
    });
    expect(await act("a", { action: "scroll", ref: "e2", deltaY: 4 })).toMatchObject({
      ok: true,
      result: { done: 'Scrolled button "Save".' },
    });

    expect(mac.posted).toEqual(["42: hello", "42: Meta+a"]);
    // Four lines of 40 pixels over 800 pixels of overflow.
    expect(scrollBar.numericValue).toBeCloseTo(0.2);
    expect(realInput).toEqual([]);
    expect(activated).toEqual([]);
  });

  it("waits for the user, and for other threads, before taking the real mouse", async () => {
    const { library, realInput } = fakeLibrary();
    const mac = fakeMacInput();
    const clock = fakeClock();
    const { look, act } = actor(
      makeComputerUse(library, "darwin", MAC_GRANTED, undefined, mac.input, clock).handle,
    );
    const hover = (threadId: string) => act(threadId, { action: "hover", ref: "e2" });
    await look("a");
    await look("b");

    mac.input.idleSeconds = () => 0.2;
    expect(await hover("a")).toMatchObject({
      ok: false,
      detail: expect.stringContaining("The user is using this Mac right now"),
    });
    expect(realInput).toEqual([]);

    const touched = clock.time - 500;
    mac.input.idleSeconds = () => (clock.time - touched) / 1_000;
    expect(await hover("a")).toMatchObject({ ok: true });
    expect(await hover("b")).toMatchObject({
      ok: false,
      detail: expect.stringContaining("Another T3 Code thread is using the mouse and keyboard"),
    });
    clock.time += 16_000;
    expect(await hover("b")).toMatchObject({ ok: true });
    expect(realInput).toEqual(["moveTo", "moveTo"]);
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
