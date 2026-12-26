// Runs in every frame, in a script world the page cannot reach, so a page cannot claim that the
// person pressed something, or that it wants the wheel when it does not.
(() => {
  const tell = (kind, data) =>
    // oxlint-disable-next-line unicorn/require-post-message-target-origin -- WebKit's bridge takes one argument.
    webkit.messageHandlers.t3.postMessage(JSON.stringify({ kind, data: data ?? null }));

  window.addEventListener("pointerdown", (event) => event.isTrusted && tell("active"), true);
  window.addEventListener(
    "keydown",
    (event) => {
      if (!event.isTrusted) return;
      if (event.key !== "Escape") {
        tell("active");
        return;
      }
      // After the page had its turn, which may have closed something of its own.
      setTimeout(() => event.defaultPrevented || event.isComposing || tell("escape"));
    },
    true,
  );

  const scrolls = (element) => {
    if (element.scrollHeight <= element.clientHeight + 1) return false;
    const overflow = getComputedStyle(element).overflowY;
    const isPage = element === document.scrollingElement;
    return overflow === "auto" || overflow === "scroll" || (isPage && overflow === "visible");
  };
  // A map takes the wheel for itself, which shows when a wheel that goes nowhere is refused.
  const takesWheel = (element, event) =>
    !element.dispatchEvent(
      new WheelEvent("wheel", {
        bubbles: true,
        cancelable: true,
        composed: true,
        clientX: event.clientX,
        clientY: event.clientY,
      }),
    );
  let wheel = false;
  window.addEventListener(
    "pointerover",
    (event) => {
      if (!event.isTrusted || !(event.target instanceof Element)) return;
      let wants = takesWheel(event.target, event);
      for (let at = event.target; at !== null && !wants; at = at.parentElement) wants = scrolls(at);
      if (wants === wheel) return;
      wheel = wants;
      tell("wheel", wants);
    },
    true,
  );
  window.addEventListener("pagehide", () => wheel && tell("wheel", false));
  document.documentElement?.addEventListener("pointerleave", () => {
    if (!wheel) return;
    wheel = false;
    tell("wheel", false);
  });
})();
