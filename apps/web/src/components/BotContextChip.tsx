import type { BotContextRecord } from "@t3tools/contracts/composerContext";
import { useGT } from "gt-react";

import { BotGuestAvatar } from "./bots/BotGuestAvatar";
import { ContextChip, ContextChipLabel } from "./ContextChip";
import { SharedTooltipTrigger } from "./ui/shared-tooltip";

/** Inline chip for a tagged bot, in the composer and in sent messages. */
export function BotContextChip(props: {
  record: Pick<BotContextRecord, "environmentId" | "label" | "pet" | "machine">;
  copyMarkdown?: string;
}) {
  const gt = useGT();
  const { record } = props;
  return (
    <SharedTooltipTrigger
      render={
        <ContextChip
          kind="mention"
          tabIndex={0}
          aria-label={gt`Bot, ${{ label: record.label }}`}
          data-markdown-copy={props.copyMarkdown}
        >
          <BotGuestAvatar environmentId={record.environmentId} pet={record.pet} size={14} />
          <ContextChipLabel>{record.label}</ContextChipLabel>
        </ContextChip>
      }
      label={
        record.machine === undefined ? gt`Your bot` : gt`Your bot on ${{ machine: record.machine }}`
      }
    />
  );
}
