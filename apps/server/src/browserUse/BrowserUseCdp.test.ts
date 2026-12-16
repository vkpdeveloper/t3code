import { expect, it } from "@effect/vitest";

import { type ExtensionCalls, ExtensionTransport } from "./BrowserUseCdp.ts";

interface Message {
  readonly id?: number;
  readonly method?: string;
  readonly sessionId?: string;
  readonly params?: Record<string, unknown>;
  readonly result?: Record<string, unknown>;
  readonly error?: { readonly message: string };
}

interface Target {
  readonly id: string;
  readonly tabId?: number;
  readonly type: string;
  readonly url: string;
  readonly title: string;
}

/** The T3 Code extension in a browser with one tab of the user's. */
const browser = () => {
  const targets: Target[] = [
    { id: "user-tab", tabId: 1, type: "page", url: "https://mail.example", title: "Mail" },
  ];
  const calls: Array<{ readonly api: string; readonly args: ReadonlyArray<unknown> }> = [];
  let listener: ((event: string, args: ReadonlyArray<unknown>) => void) | undefined;
  let nextTab = 10;
  const link: ExtensionCalls = {
    info: { version: "1", userAgent: "Mozilla/5.0 Chrome/156.0.0.0 Safari/537.36" },
    closed: new Promise(() => undefined),
    subscribe: (each) => {
      listener = each;
      return () => undefined;
    },
    call: <A>(api: string, ...args: ReadonlyArray<unknown>) => {
      calls.push({ api, args });
      const answer = (): unknown => {
        switch (api) {
          case "debugger.getTargets":
            return targets;
          case "tabs.create": {
            const tabId = nextTab++;
            targets.push({ id: `target-${tabId}`, tabId, type: "page", url: "", title: "" });
            return { id: tabId };
          }
          case "debugger.sendCommand": {
            const [debuggee, method] = args as [{ readonly tabId: number }, string];
            if (method !== "Target.getTargetInfo") return {};
            const target = targets.find((each) => each.tabId === debuggee.tabId);
            return { targetInfo: { ...target, targetId: target?.id, browserContextId: "default" } };
          }
          default:
            return {};
        }
      };
      return Promise.resolve(answer() as A);
    },
  };
  const transport = new ExtensionTransport(link);
  const seen: Message[] = [];
  transport.onmessage = (message) => seen.push(message as Message);
  return {
    transport,
    targets,
    calls,
    seen,
    emit: (event: string, ...args: ReadonlyArray<unknown>) => listener?.(event, args),
  };
};

/** Lets the transport's promise chains and queued replies run. */
const settle = async () => {
  for (let turn = 0; turn < 20; turn += 1) await Promise.resolve();
};

const opened = async (harness: ReturnType<typeof browser>, id: number) => {
  harness.transport.send({ id, method: "Target.createTarget", params: { url: "about:blank" } });
  await settle();
  return harness.seen.find((message) => message.id === id)?.result?.targetId as string;
};

it("never lets Playwright reach or change the user's own tabs", async () => {
  const harness = browser();
  const { transport, calls, seen } = harness;
  for (const [id, method, params] of [
    [1, "Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: true }],
    [2, "Target.activateTarget", { targetId: "user-tab" }],
    [3, "Browser.close", {}],
    [4, "Browser.setDownloadBehavior", { behavior: "deny" }],
    [5, "Target.attachToTarget", { targetId: "user-tab", flatten: true }],
    [6, "Target.closeTarget", { targetId: "user-tab" }],
  ] as const) {
    transport.send({ id, method, params });
  }
  await settle();

  expect(calls.filter((call) => call.api !== "debugger.getTargets")).toEqual([]);
  expect(
    seen
      .filter((message) => message.error)
      .map((message) => message.id)
      .toSorted(),
  ).toEqual([5, 6]);
});

it("opens Playwright's pages as background tabs and adopts the tabs they open", async () => {
  const harness = browser();
  const { transport, calls, seen, emit, targets } = harness;
  const adopted: Array<readonly [string, string]> = [];
  transport.onOpened = (targetId, openerId) => adopted.push([targetId, openerId]);

  const targetId = await opened(harness, 1);
  expect(calls.find((call) => call.api === "tabs.create")?.args).toEqual([
    { url: "about:blank", active: false },
  ]);
  // Playwright knows the page by the time it reads the reply.
  expect(seen.map((message) => message.method ?? message.result)).toEqual([
    "Target.attachedToTarget",
    { targetId },
  ]);
  expect(seen[0]?.params).toMatchObject({
    targetInfo: { targetId, type: "page", browserContextId: "default" },
  });

  targets.push({ id: "popup", tabId: 20, type: "page", url: "", title: "" });
  emit("webNavigation.onCreatedNavigationTarget", { tabId: 20, sourceTabId: 10 });
  emit("webNavigation.onCreatedNavigationTarget", { tabId: 1, sourceTabId: 99 });
  await settle();
  expect(adopted).toEqual([["popup", targetId]]);
  expect(transport.own).toEqual(new Set([targetId, "popup"]));
  expect(
    calls.filter((call) => call.api === "debugger.attach").map((call) => call.args[0]),
  ).toEqual([{ tabId: 10 }, { tabId: 20 }]);
});

it("shares a tab's one debugger session with Playwright's extra sessions", async () => {
  const harness = browser();
  const { transport, calls, seen, emit } = harness;
  const destroyed: string[] = [];
  transport.onDestroyed = (targetId) => destroyed.push(targetId);
  const targetId = await opened(harness, 1);
  const pageSession = seen[0]?.params?.sessionId as string;

  transport.send({ id: 2, method: "Target.attachToBrowserTarget" });
  await settle();
  const browserSession = seen.at(-1)?.result?.sessionId as string;
  transport.send({
    id: 3,
    method: "Target.attachToTarget",
    sessionId: browserSession,
    params: { targetId, flatten: true },
  });
  await settle();
  const extra = seen.at(-1)?.result?.sessionId as string;
  expect(extra).not.toBe(pageSession);

  transport.send({ id: 4, method: "Page.startScreencast", sessionId: extra, params: {} });
  await settle();
  expect(calls.at(-1)).toEqual({
    api: "debugger.sendCommand",
    args: [{ tabId: 10 }, "Page.startScreencast", {}],
  });
  emit("debugger.onEvent", { tabId: 10 }, "Page.screencastFrame", { sessionId: 1 });
  emit("debugger.onEvent", { tabId: 10 }, "Page.loadEventFired", {});
  expect(seen.slice(-2).map((message) => [message.method, message.sessionId])).toEqual([
    ["Page.screencastFrame", extra],
    ["Page.loadEventFired", pageSession],
  ]);

  // A cross-origin iframe's session, from the tab's own auto-attach.
  emit("debugger.onEvent", { tabId: 10 }, "Target.attachedToTarget", {
    sessionId: "iframe-session",
    targetInfo: { targetId: "iframe", type: "iframe", url: "", title: "" },
  });
  transport.send({ id: 5, method: "Runtime.enable", sessionId: "iframe-session" });
  transport.send({
    id: 6,
    method: "Target.attachToTarget",
    sessionId: browserSession,
    params: { targetId: "iframe", flatten: true },
  });
  await settle();
  const frameSession = seen.at(-1)?.result?.sessionId as string;
  transport.send({ id: 7, method: "Page.getFrameTree", sessionId: frameSession });
  await settle();
  expect(calls.slice(-2).map((call) => call.args.slice(0, 2))).toEqual([
    [{ tabId: 10, sessionId: "iframe-session" }, "Runtime.enable"],
    [{ tabId: 10, sessionId: "iframe-session" }, "Page.getFrameTree"],
  ]);

  // The user closed the tab: Playwright's sessions on it close, the extra ones included.
  emit("debugger.onDetach", { tabId: 10 }, "target_closed");
  expect(destroyed).toEqual([targetId]);
  const detaches = seen.filter((message) => message.method === "Target.detachedFromTarget");
  expect(detaches.map((message) => message.params?.sessionId).toSorted()).toEqual(
    [extra, frameSession, pageSession].toSorted(),
  );
});
