import { expect, it } from "@effect/vitest";

import { type CdpSocket, OwnTargetsTransport } from "./BrowserUseCdp.ts";

interface Message {
  readonly id?: number;
  readonly method?: string;
  readonly sessionId?: string;
  readonly params?: Record<string, unknown>;
  readonly result?: Record<string, unknown>;
  readonly error?: { readonly message: string };
}

const browser = () => {
  const sent: Message[] = [];
  const socket: CdpSocket = {
    send: (text) => sent.push(JSON.parse(text) as Message),
    close: () => undefined,
    onmessage: undefined,
    onclose: undefined,
  };
  const transport = new OwnTargetsTransport(socket, (url) => ({ url, background: true }));
  const seen: Message[] = [];
  transport.onmessage = (message) => seen.push(message as Message);
  return {
    transport,
    sent,
    seen,
    emit: (message: Message) => socket.onmessage?.(JSON.stringify(message)),
    answer: (method: string, result: Record<string, unknown>) => {
      const request = sent.findLast((message) => message.method === method);
      socket.onmessage?.(JSON.stringify({ id: request?.id, result }));
    },
  };
};

/** Lets the transport's promise chains and queued replies run. */
const settle = async () => {
  for (let turn = 0; turn < 10; turn += 1) await Promise.resolve();
};

const attached = (targetId: string, type = "page") => ({
  method: "Target.attachedToTarget",
  params: {
    sessionId: `session-${targetId}`,
    targetInfo: { targetId, type, url: "https://example.com", title: "" },
    waitingForDebugger: false,
  },
});

it("never lets Playwright reach or change the user's own tabs", async () => {
  const { transport, sent, seen, emit, answer } = browser();
  for (const [id, method, params] of [
    [1, "Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: true }],
    [2, "Target.activateTarget", { targetId: "user-tab" }],
    [3, "Page.bringToFront", {}],
    [4, "Browser.close", {}],
    [5, "Browser.setDownloadBehavior", { behavior: "deny" }],
    [6, "Target.attachToTarget", { targetId: "user-tab", flatten: true }],
    [7, "Target.closeTarget", { targetId: "user-tab" }],
  ] as const) {
    transport.send({ id, method, params });
  }
  emit(attached("user-tab"));
  answer("Target.getTargetInfo", {
    targetInfo: { targetId: "user-tab", type: "page", url: "", title: "" },
  });
  await settle();

  // Only a read, to tell the user's tab from an iframe in one of Browser Use's tabs.
  expect(sent.map((message) => message.method)).toEqual(["Target.getTargetInfo"]);
  expect(seen.map((message) => message.id)).toEqual([1, 2, 3, 4, 5, 7, 6]);
  expect(seen.filter((message) => message.error).map((message) => message.id)).toEqual([7, 6]);
});

it("lets Playwright attach to the cross-origin iframes in Browser Use's tabs", async () => {
  const { transport, sent, seen, emit, answer } = browser();
  transport.own.add("agent-tab");
  // A tab's own auto-attach reaches Chrome; only the browser-wide one is answered here.
  transport.send({
    id: 1,
    method: "Target.setAutoAttach",
    sessionId: "session-agent-tab",
    params: { autoAttach: true, waitForDebuggerOnStart: true, flatten: true },
  });
  expect(sent.at(-1)).toMatchObject({ id: 1, method: "Target.setAutoAttach" });

  transport.send({ id: 2, method: "Target.attachToTarget", params: { targetId: "iframe" } });
  answer("Target.getTargetInfo", {
    targetInfo: { targetId: "iframe", type: "iframe", url: "", title: "", parentId: "agent-tab" },
  });
  await settle();
  expect(sent.at(-1)).toMatchObject({ id: 2, method: "Target.attachToTarget" });
  emit(attached("iframe", "iframe"));
  expect(seen.at(-1)).toMatchObject({ method: "Target.attachedToTarget" });
});

it("opens Playwright's new pages as background tabs and adopts the tabs they open", async () => {
  const { transport, sent, seen, emit, answer } = browser();
  const opened: Array<readonly [string, string]> = [];
  transport.onOpened = (targetId, openerId) => opened.push([targetId, openerId]);

  transport.send({ id: 1, method: "Target.createTarget", params: { url: "about:blank" } });
  expect(sent.at(-1)).toMatchObject({
    method: "Target.createTarget",
    params: { url: "about:blank", background: true },
  });
  answer("Target.createTarget", { targetId: "agent-tab" });
  await settle();
  expect(sent.at(-1)).toMatchObject({
    method: "Target.attachToTarget",
    params: { targetId: "agent-tab" },
  });
  // Chrome reports the attach before it answers, so Playwright knows the page by the reply.
  emit(attached("agent-tab"));
  answer("Target.attachToTarget", { sessionId: "session-agent-tab" });
  await settle();
  expect(seen.map((message) => message.method ?? message.result)).toEqual([
    "Target.attachedToTarget",
    { targetId: "agent-tab" },
  ]);

  emit({
    method: "Target.targetCreated",
    params: {
      targetInfo: { targetId: "popup", type: "page", url: "", title: "", openerId: "agent-tab" },
    },
  });
  emit({
    method: "Target.targetCreated",
    params: { targetInfo: { targetId: "user-new-tab", type: "page", url: "", title: "" } },
  });
  expect(sent.at(-1)).toMatchObject({
    method: "Target.attachToTarget",
    params: { targetId: "popup" },
  });
  answer("Target.attachToTarget", { sessionId: "session-popup" });
  await settle();
  expect(opened).toEqual([["popup", "agent-tab"]]);
  expect(transport.own).toEqual(new Set(["agent-tab", "popup"]));
});
