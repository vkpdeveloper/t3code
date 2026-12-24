import type { EnvironmentId, ThreadId } from "@t3tools/contracts/baseSchemas";
import { useGT } from "gt-react";
import { useState } from "react";

import { useBotForThread } from "../../state/bots";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { BotPetAvatar } from "./BotPetAvatar";
import { useBotPet } from "./petRegistry";

/**
 * A bot speaking up from outside its chat: its pet calls a few times, then what it said, a reply
 * box that sends into its chat, and Open. The reply text follows the bot live, so a reply that
 * lands just after the run ends still shows.
 */
export function BotNotificationCard(props: {
  readonly environmentId: EnvironmentId;
  readonly botThreadId: ThreadId;
  readonly name: string;
  readonly petId: string;
  /** What it waits on or reports; null shows what it last said. */
  readonly notice: string | null;
  /** Its reply counts from this moment; an older one is not news. */
  readonly sinceMs: number;
  readonly needsYou: boolean;
  readonly onOpen: () => void;
  readonly onReply: (text: string) => void;
}) {
  const gt = useGT();
  const entry = useBotForThread({
    environmentId: props.environmentId,
    threadId: props.botThreadId,
  });
  const pet = useBotPet(props.environmentId, props.petId);
  const [draft, setDraft] = useState("");
  const lastReply = entry?.bot.lastReply;
  const reply =
    lastReply !== undefined && Date.parse(lastReply.at) >= props.sinceMs ? lastReply.text : null;
  const text = props.notice ?? reply;
  const send = () => {
    const trimmed = draft.trim();
    if (trimmed === "") return;
    setDraft("");
    props.onReply(trimmed);
  };

  return (
    <div className="flex min-w-0 gap-3 select-text">
      <BotPetAvatar
        pet={pet}
        state={props.needsYou ? "needs-you" : "calling"}
        size={44}
        animate
        className="t3-bot-pet-brief -mt-0.5"
      />
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex min-w-0 flex-col gap-0.5">
          <span className="truncate font-medium">{props.name}</span>
          <p
            className={
              text === null
                ? "text-muted-foreground"
                : "line-clamp-3 wrap-break-word text-foreground/90"
            }
          >
            {text ?? gt`Replied in your chat`}
          </p>
        </div>
        <div className="flex items-center gap-1.5">
          <Input
            size="sm"
            className="flex-1"
            value={draft}
            placeholder={gt`Reply to ${{ name: props.name }}`}
            aria-label={gt`Reply to ${{ name: props.name }}`}
            onValueChange={setDraft}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
              event.preventDefault();
              send();
            }}
          />
          <Button size="xs" variant="outline" onClick={props.onOpen}>
            {gt({ context: "verb, opens a bot's chat or the session it is about" })`Open`}
          </Button>
        </div>
      </div>
    </div>
  );
}
