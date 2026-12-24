import type { DesktopPetOverlaySnapshot } from "@t3tools/contracts/ipc";
import { T, useGT } from "gt-react";
import type { CSSProperties, ReactNode, Ref } from "react";

import { cn } from "~/lib/utils";
import { textDirection } from "~/textDirection";
import { bubbleTier } from "./desktopPetsLogic";

type PetChat = NonNullable<NonNullable<DesktopPetOverlaySnapshot["pet"]>["chat"]>;

const FIELD_CLASS =
  "block w-full truncate rounded-lg border bg-foreground/5 px-2.5 py-1.5 text-start outline-none";

/** What a click on the pet shows: its last message, a card that waits on the user, and a reply. */
export function PetChatBubble({
  ref,
  style,
  name,
  chat,
  answering,
  reply,
  onAnswer,
  onOpenChat,
  onLook,
  onHover,
}: {
  readonly ref: Ref<HTMLDivElement>;
  readonly style: CSSProperties;
  readonly name: string;
  readonly chat: PetChat;
  /** The user's answer to the card is on its way. */
  readonly answering: boolean;
  /** The words being written; null where the desktop cannot give the pet the keyboard. */
  readonly reply: {
    readonly open: boolean;
    readonly draft: string;
    readonly onOpen: () => void;
    readonly onClose: () => void;
    readonly onDraftChange: (draft: string) => void;
    readonly onSend: () => void;
  } | null;
  readonly onAnswer: (approve: boolean) => void;
  readonly onOpenChat: () => void;
  /** Absent when it may not look at the screen. */
  readonly onLook: (() => void) | undefined;
  readonly onHover: (hovered: boolean) => void;
}) {
  const gt = useGT();
  const said = chat.text === null ? null : bubbleTier(chat.text).text;
  const { card } = chat;
  const placeholder = gt`Message ${{ name }}`;
  return (
    <div
      ref={ref}
      data-pet-hit=""
      role="dialog"
      aria-label={name}
      className="pointer-events-auto absolute flex w-[24em] flex-col gap-2.5 rounded-xl border bg-popover p-3 leading-snug text-popover-foreground shadow-md"
      style={style}
      onPointerEnter={() => onHover(true)}
      onPointerLeave={() => onHover(false)}
    >
      {said === null ? null : (
        <p dir={textDirection(said)} className="line-clamp-5 break-words">
          {said}
        </p>
      )}
      {card === null ? null : (
        <div className="flex flex-col gap-2 rounded-lg border p-2.5">
          <p dir={textDirection(card.title)} className="line-clamp-2 font-medium break-words">
            {card.title}
          </p>
          {card.detail === null ? null : (
            <p
              dir={textDirection(card.detail)}
              className="line-clamp-3 break-words text-muted-foreground"
            >
              {card.detail}
            </p>
          )}
          <div className="flex gap-1.5">
            <BubbleButton primary disabled={answering} onClick={() => onAnswer(true)}>
              {gt`Do it`}
            </BubbleButton>
            <BubbleButton disabled={answering} onClick={() => onAnswer(false)}>
              {gt`Not now`}
            </BubbleButton>
          </div>
        </div>
      )}
      {reply === null ? null : reply.open ? (
        <input
          autoFocus
          dir="auto"
          className={cn(FIELD_CLASS, "border-primary placeholder:text-muted-foreground")}
          value={reply.draft}
          placeholder={placeholder}
          aria-label={placeholder}
          onChange={(event) => reply.onDraftChange(event.target.value)}
          onBlur={reply.onClose}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "Escape") reply.onClose();
            else if (event.key === "Enter") reply.onSend();
          }}
        />
      ) : (
        <button
          type="button"
          className={cn(FIELD_CLASS, "cursor-text", reply.draft === "" && "text-muted-foreground")}
          onClick={reply.onOpen}
        >
          {reply.draft === "" ? placeholder : reply.draft}
        </button>
      )}
      <div className="flex flex-wrap gap-1.5">
        <BubbleButton onClick={onOpenChat}>
          <T>Open chat</T>
        </BubbleButton>
        {onLook === undefined ? null : (
          <BubbleButton onClick={onLook}>
            <T>Look at my screen</T>
          </BubbleButton>
        )}
      </div>
    </div>
  );
}

// Drawn here, not with the app's Button: this window loads none of the app's theme.
function BubbleButton(props: {
  readonly primary?: boolean;
  readonly disabled?: boolean;
  readonly onClick: () => void;
  readonly children: ReactNode;
}) {
  return (
    <button
      type="button"
      disabled={props.disabled}
      className={cn(
        "cursor-pointer rounded-md px-2.5 py-1 font-medium outline-none disabled:opacity-60",
        props.primary === true
          ? "bg-primary text-primary-foreground"
          : "bg-foreground/8 text-foreground hover:bg-foreground/12",
      )}
      onClick={props.onClick}
    >
      {props.children}
    </button>
  );
}
