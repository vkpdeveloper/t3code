import {
  ASSISTANT_CITATION_MAX_TEXT_LENGTH,
  type AssistantCitation,
} from "@t3tools/contracts/assistantCitations";
import { MessageId, TurnItemId } from "@t3tools/contracts/baseSchemas";
import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { responseContextRecord } from "@t3tools/shared/composerContextReferences";
import { useGT } from "gt-react";
import {
  type Ref,
  use,
  useEffect,
  useEffectEvent,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal, flushSync } from "react-dom";

import {
  captureAssistantTextSelection,
  type AssistantCitationSourceAnchor,
} from "~/lib/assistantTextSelection";
import { isEditableFocused } from "~/lib/editableFocus";
import { ArrowUpIcon } from "~/lib/icons";
import { isElementOfAnyWindow, useOwnerWindow } from "~/lib/ownerWindow";
import {
  isSelectionRectVisible,
  observeSelectionActions,
  resolveSelectionToolbarPosition,
} from "~/lib/selectionActions";
import {
  TextFieldDictationCover,
  TextFieldSpeechControls,
  useTextFieldSpeech,
} from "~/speech/useTextFieldSpeech";
import { textDirection } from "~/textDirection";
import { observeAssistantCitationCommentSource } from "../chat/AssistantCitationSource";
import { HiddenThreadContext } from "../chat/backgroundThread";
import { Button } from "../ui/button";
import { usePortalContainer } from "../ui/portal-container";
import { setSendOrigin } from "./botChatMotion";

interface ReplyTarget {
  readonly citation: AssistantCitation;
  readonly anchor: AssistantCitationSourceAnchor & { readonly range: Range };
  readonly itemId: TurnItemId;
  readonly author: "user" | undefined;
  /** A passage the user selected; otherwise the whole message, quoted by its opening. */
  readonly excerpt: boolean;
}

export interface BotReplyBox {
  /** Opens the field on a whole message, as its Reply button does; false when it isn't shown. */
  readonly openMessage: (reply: ResponseContextRecord) => boolean;
}

// Matches selectionActions, so both placements keep the same distance from the timeline's edges.
const EDGE_MARGIN = 8;

/**
 * Replies in a bot's chat from a small field over the message. A passage selected in one finished
 * message opens it without taking focus, so copying the selection still works; a click or a typed
 * character moves into it, and the passage then stays painted. A message's Reply button opens it
 * on that message's bottom corner, focused.
 */
export function BotSelectionReply({
  ref,
  viewport,
  threadRef,
  onSend,
}: {
  ref?: Ref<BotReplyBox>;
  viewport: HTMLElement | null;
  threadRef: ScopedThreadRef;
  /** Posts the reply as its own message, settling on whether it went; false when it can't go. */
  onSend: (input: {
    readonly reply: ResponseContextRecord;
    readonly text: string;
  }) => false | Promise<boolean>;
}) {
  const gt = useGT();
  const view = useOwnerWindow();
  const portalContainer = usePortalContainer();
  const hiddenThread = use(HiddenThreadContext);
  const [passage, setPassage] = useState<ReplyTarget | null>(null);
  const [text, setText] = useState("");
  const [painted, setPainted] = useState(false);
  const anchorName = `--bot-reply-${useId()}`;
  const popoverRef = useRef<HTMLDivElement>(null);
  const fieldRef = useRef<HTMLTextAreaElement>(null);
  const actionsRef = useRef<ReturnType<typeof observeSelectionActions> | null>(null);
  const speech = useTextFieldSpeech({
    environmentId: threadRef.environmentId,
    ownerKey: JSON.stringify(["bot-selection-reply", threadRef.environmentId, threadRef.threadId]),
    text,
    textareaRef: fieldRef,
    onTextChange: setText,
  });

  const reset = () => {
    if (speech.state.phase !== "idle") speech.cancel();
    setPassage(null);
    setText("");
    setPainted(false);
  };
  // Closing on purpose also stops the selection it leaves from showing the popover again.
  const close = () => {
    actionsRef.current?.cancel();
    reset();
  };
  const closeAndRestoreSelection = () => {
    if (passage === null) return;
    const { source, range } = passage.anchor;
    // Focus left in the field would drop to the page as it closes, and whatever takes focus then
    // takes the selection with it, so the passage's message holds focus instead.
    if (popoverRef.current?.contains(view.document.activeElement)) {
      source.focus({ preventScroll: true });
    }
    close();
    if (range.collapsed) return;
    const selection = view.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  };
  const send = (value: string) => {
    const popover = popoverRef.current;
    if (passage === null || popover === null || value.trim() === "") return;
    const reply = responseContextRecord({
      citation: passage.citation,
      itemId: passage.itemId,
      ...(passage.excerpt ? { excerpt: true } : {}),
      ...(passage.author === undefined ? {} : { author: passage.author }),
      subagents: [],
    });
    const sent = onSend({ reply, text: value });
    if (sent === false) return;
    setSendOrigin(popover.getBoundingClientRect());
    view.getSelection()?.removeAllRanges();
    close();
    // A reply the server refuses comes back with its text, so nothing typed is lost.
    void sent.then((accepted) => {
      if (accepted) return;
      setPassage(passage);
      setText(value);
      setPainted(true);
    });
  };

  // A draft, focus, or dictation keeps the field open when its selection goes away.
  const onDismiss = useEffectEvent(() => {
    const kept =
      text.trim() !== "" ||
      popoverRef.current?.contains(view.document.activeElement) === true ||
      speech.state.phase !== "idle" ||
      speech.setup.open;
    if (!kept) reset();
  });
  const onSelection = useEffectEvent(() => {
    if (viewport === null) return;
    const captured = captureAssistantTextSelection(viewport, view.getSelection());
    // Rows mark the messages a passage can be quoted from; a streaming reply has no mark yet.
    const holder = captured?.source.closest<HTMLElement>("[data-bot-reply-item]");
    const messageId = captured?.source.dataset.assistantCitationSource;
    const itemId = holder?.dataset.botReplyItem;
    if (
      !captured ||
      !holder ||
      !messageId ||
      !itemId ||
      captured.selector.text.trim() === "" ||
      captured.selector.text.length > ASSISTANT_CITATION_MAX_TEXT_LENGTH
    ) {
      onDismiss();
      return;
    }
    setPainted(false);
    setPassage({
      citation: {
        version: 1,
        ...threadRef,
        messageId: MessageId.make(messageId),
        ...captured.selector,
      },
      anchor: { source: captured.source, range: captured.range, viewport },
      itemId: TurnItemId.make(itemId),
      author: holder.dataset.botReplyAuthor === "user" ? "user" : undefined,
      excerpt: true,
    });
  });
  useImperativeHandle(ref, () => ({
    openMessage: (reply) => {
      const source = viewport?.querySelector<HTMLElement>(
        `[data-assistant-citation-source="${CSS.escape(reply.citation.messageId)}"]`,
      );
      if (!viewport || !source) return false;
      // Nothing is selected, so there is nothing to paint or give back on Escape.
      const range = view.document.createRange();
      range.setStart(source, 0);
      actionsRef.current?.cancel();
      view.getSelection()?.removeAllRanges();
      flushSync(() => {
        setPainted(false);
        setPassage({
          citation: reply.citation,
          anchor: { source, range, viewport },
          itemId: reply.itemId,
          author: reply.author,
          excerpt: false,
        });
      });
      fieldRef.current?.focus({ preventScroll: true });
      return true;
    },
  }));
  const onUnavailable = useEffectEvent(() => reset());
  const onKeyDown = useEffectEvent((event: KeyboardEvent) => {
    const field = fieldRef.current;
    if (field === null || event.isComposing || event.defaultPrevented) return;
    if (popoverRef.current?.contains(event.target as Node)) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeAndRestoreSelection();
      return;
    }
    // A typed character starts the reply: focus moves first, so the key lands in the field. The
    // chat composer keeps focus while timeline text is selected, so a key typed there counts too.
    const inComposer =
      isElementOfAnyWindow(event.target) &&
      event.target.closest('[data-chat-composer-main-surface="true"]') !== null;
    if (
      event.key.length === 1 &&
      !event.ctrlKey &&
      !event.metaKey &&
      !event.altKey &&
      (inComposer || !isEditableFocused(event.target))
    ) {
      field.focus({ preventScroll: true });
    }
  });
  const place = useEffectEvent(() => {
    const popover = popoverRef.current;
    if (popover === null || passage === null) return;
    const { range, source, viewport: bounds } = passage.anchor;
    const box = bounds.getBoundingClientRect();
    if (!passage.excerpt) {
      const bubble =
        source.closest("[data-bot-reply-bubble], [data-user-message-bubble]") ?? source;
      const rect = bubble.getBoundingClientRect();
      if (!source.isConnected || !isSelectionRectVisible(rect, [box])) {
        popover.style.visibility = "hidden";
        return;
      }
      // On the bubble's bottom corner on its own side, kept inside the timeline.
      const { offsetWidth: width, offsetHeight: height } = popover;
      const minLeft = Math.max(box.left, 0) + EDGE_MARGIN;
      const maxLeft = Math.min(box.right, view.innerWidth) - EDGE_MARGIN - width;
      const minTop = Math.max(box.top, 0) + EDGE_MARGIN;
      const maxTop = Math.min(box.bottom, view.innerHeight) - EDGE_MARGIN - height;
      const left = passage.author === "user" ? rect.right - width : rect.left;
      popover.style.visibility = "";
      popover.style.left = `${Math.max(minLeft, Math.min(left, maxLeft))}px`;
      popover.style.top = `${Math.max(minTop, Math.min(rect.bottom - height, maxTop))}px`;
      return;
    }
    const rect = range.getBoundingClientRect();
    if (!range.startContainer.isConnected || !isSelectionRectVisible(rect, [box])) {
      popover.style.visibility = "hidden";
      return;
    }
    const position = resolveSelectionToolbarPosition({
      bounds: box,
      selection: rect,
      // Above the start of the selection, flush with its first line.
      anchorLeft: (range.getClientRects()[0] ?? rect).left,
      size: { width: popover.offsetWidth, height: popover.offsetHeight },
      viewport: { width: view.innerWidth, height: view.innerHeight },
    });
    popover.style.visibility = "";
    popover.style.left = `${position.x}px`;
    popover.style.top = `${position.y}px`;
  });

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- places the popover DOM node by the selection before paint; its height follows the reply's lines
  useLayoutEffect(() => place());

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- follows the document selection in the timeline to offer a reply to it
  useEffect(() => {
    if (viewport === null) return;
    const actions = observeSelectionActions({
      element: viewport,
      getActionElement: () => popoverRef.current,
      restoreAfterScroll: true,
      immediateMultiClick: true,
      onSelection,
      onDismiss,
    });
    actionsRef.current = actions;
    view.document.addEventListener("selectionchange", actions.selectionChanged);
    return () => {
      view.document.removeEventListener("selectionchange", actions.selectionChanged);
      actions.dispose();
      actionsRef.current = null;
    };
  }, [view, viewport]);

  const shown = passage !== null;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- listens on the document for a typed character or Escape while the popover shows
  useEffect(() => {
    if (!shown || hiddenThread) return;
    view.document.addEventListener("keydown", onKeyDown, true);
    return () => view.document.removeEventListener("keydown", onKeyDown, true);
  }, [hiddenThread, shown, view]);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- keeps the popover on its passage while the timeline scrolls under it, hiding it out of view
  useEffect(() => {
    if (passage === null) return;
    const scroller = passage.anchor.viewport;
    let frame: number | null = null;
    const onScroll = () => {
      if (frame !== null) return;
      frame = view.requestAnimationFrame(() => {
        frame = null;
        place();
      });
    };
    scroller.addEventListener("scroll", onScroll, { capture: true, passive: true });
    return () => {
      scroller.removeEventListener("scroll", onScroll, { capture: true });
      if (frame !== null) view.cancelAnimationFrame(frame);
    };
  }, [passage, view]);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- paints the passage with a CSS highlight once focus in the field has taken the document selection
  useEffect(() => {
    if (passage === null || !painted) return;
    return observeAssistantCitationCommentSource({
      anchor: passage.anchor,
      anchorName,
      citation: passage.citation,
      onUnavailable,
    });
  }, [anchorName, painted, passage]);

  if (passage === null) return null;
  const canSend = text.trim() !== "" && !speech.preparing;
  const quote = passage.citation.text.replace(/\s+/g, " ").trim();
  return createPortal(
    <div
      ref={popoverRef}
      className="fixed z-50 flex w-80 max-w-[calc(100vw-1rem)] flex-col rounded-3xl border border-border bg-popover p-1 ps-3.5 text-popover-foreground shadow-lg sm:pe-1.5"
      data-bot-selection-reply=""
      // Clicks keep the selection; anywhere but a button they move into the field.
      onPointerDown={(event) => {
        const target = event.target as HTMLElement;
        if (target === fieldRef.current) return;
        event.preventDefault();
        if (target.closest("button") === null) fieldRef.current?.focus({ preventScroll: true });
      }}
      onKeyDown={(event) => event.stopPropagation()}
    >
      <div className="flex min-w-0 items-center gap-2 pe-2 pt-1.5">
        <span aria-hidden="true" className="h-3.5 w-0.5 shrink-0 rounded-full bg-primary" />
        <span dir={textDirection(quote)} className="truncate text-muted-foreground text-xs">
          {quote}
        </span>
      </div>
      <div className="flex items-end gap-1">
        <div className="min-w-0 flex-1">
          <TextFieldDictationCover speech={speech} inset="flush">
            <textarea
              ref={fieldRef}
              rows={1}
              readOnly={speech.freezesEditor}
              aria-label={
                passage.excerpt ? gt`Reply to the selected text` : gt`Reply to this message`
              }
              placeholder={gt({
                context: "placeholder of a field that replies to a message",
              })`Reply`}
              dir={textDirection(text)}
              value={text}
              onChange={(event) => setText(event.currentTarget.value)}
              onFocus={() => setPainted(passage.excerpt)}
              // A whole-message reply with nothing in it closes once focus moves on.
              onBlur={(event) => {
                if (
                  !passage.excerpt &&
                  text.trim() === "" &&
                  speech.state.phase === "idle" &&
                  !speech.setup.open &&
                  !popoverRef.current?.contains(event.relatedTarget)
                ) {
                  close();
                }
              }}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                if (event.key === "Escape") {
                  event.preventDefault();
                  if (speech.state.phase === "idle") closeAndRestoreSelection();
                  else speech.cancel();
                } else if (event.key === "Enter" && !event.shiftKey && !event.altKey) {
                  event.preventDefault();
                  speech.submitAfterDictation(send);
                }
              }}
              className="field-sizing-content block max-h-[5.75rem] w-full resize-none bg-transparent py-1.5 text-base leading-5 outline-none placeholder:text-muted-foreground sm:text-sm"
            />
          </TextFieldDictationCover>
        </div>
        {/* One text line tall, so the mic and send center on the field's last line. */}
        <div className="flex h-8 shrink-0 items-center gap-1">
          <TextFieldSpeechControls speech={speech} />
          <Button
            type="button"
            size="icon-sm-pill"
            disabled={!canSend}
            aria-label={gt`Send reply`}
            onClick={() => speech.submitAfterDictation(send)}
          >
            <ArrowUpIcon />
          </Button>
        </div>
      </div>
    </div>,
    portalContainer ?? view.document.body,
  );
}
