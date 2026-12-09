import { useAtomValue } from "@effect/atom-react";
import { botUiIndexPath, readBotUiAction } from "@t3tools/client-runtime/bots";
import { deriveWorkspaceMutationId } from "@t3tools/client-runtime/state/threads";
import type { AssetResource, ScopedThreadRef } from "@t3tools/contracts";
import { T, useGT } from "gt-react";
import { AppWindowIcon } from "lucide-react";
import { lazy, Suspense, useEffect, useEffectEvent, useRef, useState } from "react";
import { Atom } from "effect/reactivity";

import { useAssetUrlState } from "../../assets/assetUrls";
import { cn } from "../../lib/utils";
import { appAtomRegistry } from "../../rpc/atomRegistry";
import { botPanelOpenAtom, type EnvironmentBot } from "../../state/bots";
import { useQuietThreadVisibleTurnItems } from "../../state/entities";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { Button } from "../ui/button";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";

const WorkspaceBrowserPreview = lazy(() =>
  import("../files/FilePreviewPanel").then((module) => ({
    default: module.WorkspaceBrowserPreview,
  })),
);

const SENT_ACKNOWLEDGEMENT_MS = 2_000;

/** The bot whose page is showing in place of its chat, as `environmentId:botId`. */
const openBotUiAtom = Atom.make<string | null>(null).pipe(
  Atom.keepAlive,
  Atom.withLabel("web-bot-ui-open"),
);

/** Bumped when a page is removed from settings, which the bot's thread does not see. */
const botUiRemovalsAtom = Atom.make(0).pipe(Atom.keepAlive, Atom.withLabel("web-bot-ui-removals"));

const botKey = (entry: EnvironmentBot) => `${entry.environmentId}:${entry.bot.id}`;

/**
 * The bot's page, `ui/index.html` in its folder, served through the same signed preview grant as
 * any workspace HTML file: it can load files beside it in `ui/` and nothing else. It is minted
 * again whenever the bot's thread touches its workspace, which tells whether the page exists and
 * reloads it when a file it loaded changed.
 */
function useBotUi(entry: EnvironmentBot) {
  const threadRef = { environmentId: entry.environmentId, threadId: entry.bot.threadId };
  const mutationId = deriveWorkspaceMutationId(useQuietThreadVisibleTurnItems(threadRef), null);
  const revision = JSON.stringify([mutationId, useAtomValue(botUiRemovalsAtom)]);
  const resource: AssetResource = {
    _tag: "workspace-file",
    threadId: entry.bot.threadId,
    // The path the preview below mints with, so both share one URL.
    path: botUiIndexPath(entry.bot),
  };
  const url = useAssetUrlState(entry.environmentId, resource, revision);
  return { threadRef, revision, available: url._tag === "Success" };
}

/** Switches the bot view between chat and the bot's page; absent until the bot writes one. */
export function BotUiToggle({ entry }: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { available } = useBotUi(entry);
  const open = useAtomValue(openBotUiAtom) === botKey(entry);
  if (!available) return null;
  const label = open ? gt`Show chat` : gt`Show page`;
  return (
    <SharedTooltipTrigger
      render={
        <Button
          size="icon-sm"
          variant="ghost-muted"
          aria-label={label}
          aria-pressed={open}
          onClick={() => appAtomRegistry.set(openBotUiAtom, open ? null : botKey(entry))}
        />
      }
      label={label}
      side="bottom"
    >
      <AppWindowIcon />
    </SharedTooltipTrigger>
  );
}

/** The bot's page over its chat, while open. Presses in it wake the bot. */
export function BotUiPane({ entry }: { readonly entry: EnvironmentBot }) {
  const { threadRef, revision, available } = useBotUi(entry);
  const open = useAtomValue(openBotUiAtom) === botKey(entry);
  const panelOpen = useAtomValue(botPanelOpenAtom);
  if (!open || !available) return null;
  return (
    <div
      // Leaves the bot side panel, w-80 from the small breakpoint up, uncovered.
      className={cn("absolute inset-0 z-10 flex flex-col bg-background", panelOpen && "sm:end-80")}
    >
      <BotUiFrame key={botKey(entry)} entry={entry} threadRef={threadRef} revision={revision} />
    </div>
  );
}

function BotUiFrame({
  entry,
  threadRef,
  revision,
}: {
  readonly entry: EnvironmentBot;
  readonly threadRef: ScopedThreadRef;
  readonly revision: string;
}) {
  const gt = useGT();
  const container = useRef<HTMLDivElement>(null);
  const [sentAt, setSentAt] = useState<number | null>(null);
  const sendAction = useAtomCommand(serverEnvironment.sendBotUiAction);
  const onMessage = useEffectEvent((event: MessageEvent) => {
    // Only the page's own frames; the preview swaps in a new frame for each revision.
    const frames = container.current?.querySelectorAll("iframe") ?? [];
    if (![...frames].some((frame) => frame.contentWindow === event.source)) return;
    const action = readBotUiAction(event.data);
    // A page script can post on its own; only a press the user just made wakes the bot.
    if (action === null || navigator.userActivation?.isActive === false) return;
    void sendAction({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, ...action },
    }).then((result) => {
      if (result._tag === "Success") setSentAt(Date.now());
    });
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- window message listener for the page's action posts
  useEffect(() => {
    const listener = (event: MessageEvent) => onMessage(event);
    window.addEventListener("message", listener);
    return () => window.removeEventListener("message", listener);
  }, []);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- hides the sent acknowledgement after a moment
  useEffect(() => {
    if (sentAt === null) return;
    const timer = setTimeout(() => setSentAt(null), SENT_ACKNOWLEDGEMENT_MS);
    return () => clearTimeout(timer);
  }, [sentAt]);
  return (
    <div ref={container} className="relative flex min-h-0 flex-1 flex-col">
      <Suspense fallback={null}>
        <WorkspaceBrowserPreview
          environmentId={entry.environmentId}
          threadRef={threadRef}
          draft={false}
          absolutePath={botUiIndexPath(entry.bot)}
          workspaceRoot={entry.bot.folder}
          title={gt`${{ name: entry.bot.name }} page`}
          workspaceMutationId={revision}
        />
      </Suspense>
      {sentAt === null ? null : (
        <span
          role="status"
          className="absolute end-3 top-3 rounded-md bg-background px-2 py-1 text-xs shadow-sm ring-1 ring-border"
        >
          <T>Sent</T>
        </span>
      )}
    </div>
  );
}

/** Settings row that deletes the bot's page after a confirm; absent while it has none. */
export function BotUiRemoveField({ entry }: { readonly entry: EnvironmentBot }) {
  const { available } = useBotUi(entry);
  const [confirming, setConfirming] = useState(false);
  const [removing, setRemoving] = useState(false);
  const removeUi = useAtomCommand(serverEnvironment.removeBotUi);
  const canOperate = useAtomValue(
    serverEnvironment.removeBotUi.permissionAtom(entry.environmentId),
  );
  if (!available) return null;
  if (!confirming) {
    return (
      <div className="flex items-center justify-between gap-2 text-sm">
        <T>This bot has its own page.</T>
        <Button
          variant="outline"
          size="sm"
          disabled={!canOperate}
          onClick={() => setConfirming(true)}
        >
          <T>Remove page…</T>
        </Button>
      </div>
    );
  }
  return (
    <div className="space-y-2 rounded-lg border border-destructive/30 p-3">
      <p className="text-sm">
        <T>Delete the bot's page? The bot can make a new one later.</T>
      </p>
      <div className="flex gap-2">
        <Button
          variant="destructive"
          size="sm"
          disabled={removing || !canOperate}
          onClick={async () => {
            setRemoving(true);
            const result = await removeUi({
              environmentId: entry.environmentId,
              input: { botId: entry.bot.id },
            });
            setRemoving(false);
            if (result._tag === "Success") {
              setConfirming(false);
              appAtomRegistry.set(botUiRemovalsAtom, appAtomRegistry.get(botUiRemovalsAtom) + 1);
            }
          }}
        >
          <T>Remove page</T>
        </Button>
        <Button variant="outline" size="sm" onClick={() => setConfirming(false)}>
          <T>Keep it</T>
        </Button>
      </div>
    </div>
  );
}
