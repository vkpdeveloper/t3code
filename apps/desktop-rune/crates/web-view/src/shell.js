// Runs in the top document of a framed web view, in a script world the page cannot reach. It holds
// the page in a sandboxed frame and passes messages between it and the app.
//
// `config` is { url, title, allow, proof }. With a proof the page is a tool app, which answers over
// a private port: apps/web/src/components/chat/mcpAppDocumentLink.ts is the same protocol.
// oxlint-disable-next-line no-unused-expressions -- The app calls this function with its settings.
(config) => {
  const LOAD_TIMEOUT_MS = 5000;
  const MAX_UNCONFIRMED = 256;
  const tell = (kind, data) =>
    // oxlint-disable-next-line unicorn/require-post-message-target-origin -- WebKit's bridge takes one argument.
    webkit.messageHandlers.t3.postMessage(JSON.stringify({ kind, data: data ?? null }));

  const frame = document.createElement("iframe");
  // Never allow-same-origin: the opaque origin keeps the page out of the server's session.
  frame.setAttribute("sandbox", "allow-scripts allow-forms");
  frame.allow = config.allow;
  frame.title = config.title;
  frame.referrerPolicy = "no-referrer";
  frame.src = config.url;

  let port;
  let stopped = false;
  let loaded = false;
  let timeout;
  let nextProbe = 0;
  const unconfirmed = new Map();

  const stop = (reason) => {
    if (stopped) return;
    stopped = true;
    clearTimeout(timeout);
    if (port !== undefined) {
      port.onmessage = null;
      port.close();
    }
    unconfirmed.clear();
    frame.remove();
    tell("gone", reason);
  };

  const connect = (event) => {
    const [candidate] = event.ports;
    const isProof = event.data?.t3 === "t3-mcp-app-document" && event.data.proof === config.proof;
    if (!isProof || event.ports.length !== 1) {
      for (const transferred of event.ports) transferred.close();
      stop("missing");
      return;
    }
    clearTimeout(timeout);
    port = candidate;
    port.onmessage = (reply) => {
      if (stopped) return;
      if (reply.data?.closed === true) {
        stop("navigated");
        return;
      }
      const probe = reply.data?.alive;
      if (typeof probe !== "number" || !unconfirmed.has(probe)) return;
      const data = unconfirmed.get(probe);
      unconfirmed.delete(probe);
      tell("message", data);
    };
  };

  window.addEventListener("message", (event) => {
    if (stopped || event.source === null || event.source !== frame.contentWindow) return;
    if (config.proof === null) {
      tell("message", event.data);
    } else if (port === undefined) {
      connect(event);
    } else if (unconfirmed.size < MAX_UNCONFIRMED) {
      unconfirmed.set(nextProbe, event.data);
      port.postMessage({ alive: nextProbe++ });
    }
  });

  frame.addEventListener("load", () => {
    if (config.proof !== null) {
      if (loaded) stop(port === undefined ? "missing" : "navigated");
      // The page's first message and the load can come in either order.
      else if (port === undefined) timeout = setTimeout(() => stop("missing"), LOAD_TIMEOUT_MS);
    }
    loaded = true;
    if (!stopped) tell("loaded");
  });

  document.body.append(frame);

  globalThis.t3Send = (message) => {
    if (stopped) return;
    if (config.proof === null) frame.contentWindow?.postMessage(message, "*");
    else port?.postMessage({ message, origin: window.location.origin });
  };
};
