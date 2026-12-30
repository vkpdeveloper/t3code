import { fileAttachmentTooLargeMessage } from "@t3tools/client-runtime/state/attachments";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { PROVIDER_SEND_TURN_MAX_FILE_BYTES } from "@t3tools/contracts/chatAttachment";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { msg } from "gt-i18n";
import { Platform } from "nitro-ui-core";

import { m } from "../../i18n/messages.ts";
import { visibleNavigationTabs } from "../../navigation/navigationTabs.ts";
import {
  activeNavigationRouteAtom,
  openNewChatWithDraft,
  openTabDetail,
} from "../../navigation/rootNavigation.ts";
import { onAppStateChange } from "../../platform/deviceSignals.ts";
import { t3Platform } from "../../platform/native.ts";
import { environmentBots, type EnvironmentBot } from "../../state/bots.ts";
import { addSharedAttachmentFiles } from "../../state/composerAttachments.ts";
import { readComposerDraft, waitForComposerDraftsLoaded } from "../../state/composerDrafts.ts";
import { environmentCatalog } from "../../state/environments.ts";
import { beginNewChat, newChatDraftAtom, newChatSent, updateNewChat } from "../../state/newChat.ts";
import { readPreferences } from "../../state/preferences.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { environmentProjects } from "../../state/threads.ts";
import { alert, chooseOption, showAlert } from "../../ui/uikit.ts";
import { botChatTarget, openBotChat } from "../bots/botRoutes.ts";
import { queueComposerDraft } from "../thread/Composer.tsx";
import { globalVoiceSession } from "../voice/voiceSession.ts";
import {
  incomingShareFingerprint,
  mergeSharedText,
  parseIncomingSharePayloads,
  type ParsedIncomingShare,
} from "./incomingShareModel.ts";
import { waitForShareDestination } from "./ShareBotDestinations.tsx";

const INITIAL_SHARE_CHECK_DELAY_MS = 350;
const NEW_CHAT_OPEN_TIMEOUT_MS = 3_000;

let installed = false;
let running = false;
let pendingRerun = false;
let pendingClearFingerprint: string | null = null;
let waitingForTarget: ParsedIncomingShare | null = null;

function resolveNewChatEnvironmentId(): EnvironmentId | null {
  const draft = appAtomRegistry.get(newChatDraftAtom);
  if (draft?.environmentId) return draft.environmentId;
  const firstProject = appAtomRegistry.get(environmentProjects.projectsAtom)[0];
  if (firstProject) return firstProject.environmentId;
  const catalog = appAtomRegistry.get(environmentCatalog.catalogValueAtom);
  const firstEntry = catalog.entries.values().next().value;
  return firstEntry?.target.environmentId ?? null;
}

async function applyShareToTarget(
  share: ParsedIncomingShare,
  target: ScopedThreadRef,
): Promise<void> {
  await waitForComposerDraftsLoaded().catch(() => undefined);
  const key = `${target.environmentId}:${target.threadId}`;
  // The user did not include this share when they pressed Send. Keep it with the transcript for review.
  globalVoiceSession.cancelPendingSend(key);
  if (share.text) {
    const merged = mergeSharedText(readComposerDraft(key).text, share.text);
    queueComposerDraft(target, merged, "append");
  }
  const imported = await addSharedAttachmentFiles({
    key,
    environmentId: target.environmentId,
    fileURLs: share.fileURLs,
  });
  const warnings = [
    ...share.oversizedNames.map((name) =>
      fileAttachmentTooLargeMessage(name, PROVIDER_SEND_TURN_MAX_FILE_BYTES, m),
    ),
    ...imported.warnings,
  ];
  if (warnings.length > 0) {
    void showAlert(m(msg("Some shared content was skipped")), warnings.join("\n"));
  }
}

async function cleanupShareFiles(uris: ReadonlyArray<string>): Promise<void> {
  const platform = t3Platform();
  await Promise.all(uris.map((uri) => platform.removeFileAtUri(uri).catch(() => undefined)));
}

/** Resolves once the new chat is on screen; false when it has not opened in time. */
function newChatOnScreen(): Promise<boolean> {
  const isOpen = () => appAtomRegistry.get(activeNavigationRouteAtom).name === "NewChat";
  if (isOpen()) return Promise.resolve(true);
  return new Promise((resolve) => {
    const finish = (opened: boolean) => {
      clearTimeout(timer);
      stop();
      resolve(opened);
    };
    const timer = setTimeout(() => finish(false), NEW_CHAT_OPEN_TIMEOUT_MS);
    const stop = appAtomRegistry.subscribe(activeNavigationRouteAtom, () => {
      if (isOpen()) finish(true);
    });
  });
}

/**
 * Android: opens the project picker over the new chat to ask whether a bot takes the share, as
 * apps/mobile's picker does. Null leaves it to the new chat.
 */
async function chooseShareBot(): Promise<EnvironmentBot | null> {
  if (Platform.OS !== "android") return null;
  if (appAtomRegistry.get(environmentBots.environmentBotsAtom).length === 0) return null;
  // A tab opened by a cold start takes the picker only once its stack has mounted.
  if (!(await newChatOnScreen())) return null;
  const { navigationTabOrder, hiddenNavigationTabs } = readPreferences();
  const showsChats = visibleNavigationTabs(navigationTabOrder, hiddenNavigationTabs).includes(
    "threads",
  );
  const destination = waitForShareDestination();
  openTabDetail(showsChats ? "Chats" : "SettingsTab", "NewChatProject");
  return destination;
}

async function shareToBot(share: ParsedIncomingShare, entry: EnvironmentBot): Promise<void> {
  const target = botChatTarget(entry);
  openBotChat(target);
  try {
    await applyShareToTarget(share, target);
  } catch {
    alert(
      m(msg("Could not import shared content")),
      m(msg("The shared content could not be saved.")),
    );
  }
}

async function presentShare(share: ParsedIncomingShare): Promise<boolean> {
  const activeRoute = appAtomRegistry.get(activeNavigationRouteAtom);
  // If an existing thread is currently open on screen, let the user pick current thread vs new chat.
  if (activeRoute.name === "Thread" && activeRoute.threadRef !== null) {
    const choice = await chooseOption(m(msg("Add shared content")), [
      { title: m(msg("Current thread")), selected: false },
      { title: m(msg("New chat")), selected: false },
    ]);
    if (choice === 0) {
      await applyShareToTarget(share, activeRoute.threadRef);
      return true;
    }
    if (choice < 0) return false;
  }

  const sending = activeRoute.name === "NewChat" ? appAtomRegistry.get(newChatDraftAtom) : null;
  // A share that arrives mid-send goes to the next draft, not the thread being sent.
  if (sending !== null) await newChatSent(sending.threadId);
  let draft = appAtomRegistry.get(newChatDraftAtom);
  const startsNewChat =
    appAtomRegistry.get(activeNavigationRouteAtom).name !== "NewChat" || draft === null;
  if (startsNewChat) {
    beginNewChat();
    // Keep the environment the sent draft was on, which the share would have used before.
    if (sending?.environmentId && appAtomRegistry.get(newChatDraftAtom)?.environmentId === null) {
      updateNewChat({ environmentId: sending.environmentId });
    }
    draft = appAtomRegistry.get(newChatDraftAtom);
  }
  const environmentId = resolveNewChatEnvironmentId();
  if (draft === null || environmentId === null) {
    openNewChatWithDraft();
    return false;
  }

  openNewChatWithDraft();
  // A share that arrives over an open new chat goes into it, as in apps/mobile.
  const bot = startsNewChat ? await chooseShareBot() : null;
  if (bot !== null) {
    await shareToBot(share, bot);
    return true;
  }
  // The picker may have moved the draft to another environment, whose composer then shows it.
  const chosen = appAtomRegistry.get(newChatDraftAtom);
  await applyShareToTarget(share, {
    environmentId:
      (chosen?.threadId === draft.threadId ? chosen.environmentId : null) ?? environmentId,
    threadId: draft.threadId,
  });
  return true;
}

async function ingestOnce(): Promise<void> {
  const platform = t3Platform();
  let payloads;
  try {
    payloads = platform.getIncomingSharePayloads();
  } catch {
    return;
  }
  if (payloads.length === 0) {
    pendingClearFingerprint = null;
    return;
  }

  const parsed = parseIncomingSharePayloads(payloads);
  if (parsed !== null && parsed.fingerprint !== pendingClearFingerprint) {
    const applied = await presentShare(parsed);
    if (!applied && resolveNewChatEnvironmentId() === null) {
      waitingForTarget = parsed;
      return;
    }
    pendingClearFingerprint = parsed.fingerprint;
  }

  // Retry a failed clear without importing twice. A later share can have identical content.
  waitingForTarget = null;
  if (parsed !== null) await cleanupShareFiles(parsed.allFileURIs);
  try {
    // Both platforms keep one batch. A new share can replace it while we wait for the picker or files.
    if (
      parsed !== null &&
      incomingShareFingerprint(platform.getIncomingSharePayloads()) !== parsed.fingerprint
    ) {
      pendingRerun = true;
    } else {
      platform.clearIncomingSharePayloads();
    }
    pendingClearFingerprint = null;
  } catch {}
}

function triggerIngest(): void {
  if (running) {
    pendingRerun = true;
    return;
  }
  running = true;
  void (async () => {
    do {
      pendingRerun = false;
      await ingestOnce().catch(() => undefined);
    } while (pendingRerun);
    running = false;
  })();
}

/**
 * Installs app-lifetime incoming share ingestion for iOS Share Extension and Android Share Intent.
 * Defers initial check past cold launch so startup stays under 500ms.
 */
export function installIncomingShareRuntime(): () => void {
  if (installed) return () => {};
  installed = true;

  const platform = t3Platform();
  try {
    platform.setIncomingShareListener(() => triggerIngest());
  } catch {}

  const stopAppState = onAppStateChange((state) => {
    if (state === "active") triggerIngest();
  });

  // If a share arrived before any environment loaded, deliver it once the catalog settles.
  const stopCatalog = appAtomRegistry.subscribe(environmentCatalog.catalogValueAtom, (catalog) => {
    if (catalog.isReady && waitingForTarget !== null && catalog.entries.size > 0) {
      triggerIngest();
    }
  });

  const initialTimer = setTimeout(() => triggerIngest(), INITIAL_SHARE_CHECK_DELAY_MS);

  return () => {
    clearTimeout(initialTimer);
    stopAppState();
    stopCatalog();
    try {
      platform.setIncomingShareListener(undefined);
    } catch {}
    installed = false;
  };
}
