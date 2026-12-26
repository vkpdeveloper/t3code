// Only our isolated world sees the bridge. Ignore events from the page and nested frames.
(() => {
  if (window === window.top || window.parent !== window.top) return;
  window.addEventListener(
    "contextmenu",
    (event) => {
      if (!event.isTrusted || !event.cancelable) return;
      const active = document.activeElement;
      if (active?.matches("input,textarea") || active?.isContentEditable) return;
      const selection = document.getSelection();
      if (!selection || selection.isCollapsed) return;
      const text = selection.toString().trim();
      if (!text || text.length > 8000) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      // oxlint-disable-next-line unicorn/require-post-message-target-origin -- WebKit takes one argument.
      webkit.messageHandlers.t3.postMessage(JSON.stringify({ kind: "selection", data: text }));
    },
    true,
  );
})();
