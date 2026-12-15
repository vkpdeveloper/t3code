import { COMPOSER_TOOL_DESCRIPTIONS } from "@t3tools/client-runtime/composerThreadItems";
import { COMPOSER_TOOL_NAMES, type ComposerTool } from "@t3tools/shared/composerInlineTokens";
import { useMessages } from "gt-react";

import { AppWindowIcon, Globe2, MonitorIcon } from "~/lib/icons";
import { ContextChipShell } from "../contextChipParts";

/** Agent Browser wears the browser panel's globe, so Browser Use is a browser window. */
export const TOOL_MENTION_ICONS = {
  "browser-use": AppWindowIcon,
  "agent-browser": Globe2,
  "computer-use": MonitorIcon,
} as const satisfies Record<ComposerTool, unknown>;

/** `@Browser Use`, `@Agent Browser` or `@Computer Use` as its name; copying keeps the mention. */
export function ToolMentionChip(props: { tool: ComposerTool; source: string }) {
  const messages = useMessages();
  const Icon = TOOL_MENTION_ICONS[props.tool];
  return (
    <ContextChipShell
      kind="tool"
      icon={<Icon aria-hidden="true" />}
      label={COMPOSER_TOOL_NAMES[props.tool]}
      tooltip={messages(COMPOSER_TOOL_DESCRIPTIONS[props.tool])}
      data-markdown-copy={props.source}
    />
  );
}
