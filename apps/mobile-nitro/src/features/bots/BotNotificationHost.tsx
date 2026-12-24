import { useAtomValue } from "@effect/atom-react";
import { botAskActions, botTakesReply } from "@t3tools/client-runtime/bot-notices";
import { BOT_PET_FRAMES_PER_STATE } from "@t3tools/contracts/botPets";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  AnimationCurve,
  GestureRecognizerState,
  PanGestureRecognizer,
  Text,
  type TextInputRef,
  useRootContext,
  View,
} from "nitro-ui-renderer";

import { m as mNow, useMessages } from "../../i18n/messages.ts";
import { useBotForThread } from "../../state/bots.ts";
import { readComposerDraft } from "../../state/composerDrafts.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { useDeadlinePassed } from "../../state/threadList.ts";
import { enqueueMessage } from "../../state/threadOutbox.ts";
import { environmentThreadDetails, warmThread } from "../../state/threads.ts";
import { Button } from "../../ui/Button.tsx";
import { type EnterMotion, EnterView } from "../../ui/enterMotion.tsx";
import { GlassSurface } from "../../ui/GlassSurface.tsx";
import { useSafeArea } from "../../ui/safeArea.ts";
import { TextInput } from "../../ui/TextInput.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { alert, dismissKeyboard, impactHaptic, isReduceMotionEnabled } from "../../ui/uikit.ts";
import { mergeSharedText } from "../sharing/incomingShareModel.ts";
import { queueComposerDraft } from "../thread/Composer.tsx";
import {
  answerBotInAppNotice,
  answerBotInAppNoticeInWords,
  type BotInAppNotice,
  botInAppNoticeAtom,
  closeBotInAppNotice,
  holdBotInAppNotice,
} from "./botInAppNotices.ts";
import { BotPetAvatar } from "./BotPetAvatar.tsx";
import { openBotChat } from "./botRoutes.ts";
import { useBotPet } from "./petSprites.ts";
import { PET_FRAME_MS } from "./petTicker.ts";

// Long enough to read a few lines and start a reply; typing or an answer on its way holds it open.
const BOT_NOTICE_TIMEOUT_MS = 12_000;
// The pet calls three times, then holds still.
const PET_CALL_MS = PET_FRAME_MS * BOT_PET_FRAMES_PER_STATE * 3;
const cardEntering = (): EnterMotion => ({ duration: 0.2, translateY: -24 });
const SWIPE_SECONDS = 0.16;
const THREAD_LOAD_TIMEOUT_MS = 15_000;

// A sheet covers everything the app draws under it, so each carries a host of its own and the
// front one draws the card.
const noticeHostsAtom = Atom.make<ReadonlyArray<symbol>>([]).pipe(
  Atom.keepAlive,
  Atom.withLabel("nitro:bot-notice-hosts"),
);

// A reply being typed, kept for the next host when the sheet under its card closes.
let typedReply = { noticeId: "", text: "" };

/** The card a bot raises at the top of the screen while its chat is not open. */
export function BotNotificationHost() {
  const [host] = useState(() => Symbol("bot-notice-host"));
  const front = useAtomValue(noticeHostsAtom, (hosts) => hosts.at(-1) === host);
  const notice = useAtomValue(botInAppNoticeAtom);
  useEffect(() => {
    appAtomRegistry.set(noticeHostsAtom, [...appAtomRegistry.get(noticeHostsAtom), host]);
    return () =>
      appAtomRegistry.set(
        noticeHostsAtom,
        appAtomRegistry.get(noticeHostsAtom).filter((candidate) => candidate !== host),
      );
  }, [host]);
  return front && notice !== null ? <BotNotificationCard key={notice.id} notice={notice} /> : null;
}

function waitForThread(ref: ScopedThreadRef): Promise<boolean> {
  const atom = environmentThreadDetails.threadAtom(ref);
  if (appAtomRegistry.get(atom) !== null) return Promise.resolve(true);
  return new Promise((resolve) => {
    const finish = (loaded: boolean) => {
      clearTimeout(timer);
      stop();
      resolve(loaded);
    };
    const timer = setTimeout(() => finish(false), THREAD_LOAD_TIMEOUT_MS);
    const stop = appAtomRegistry.subscribe(atom, (thread) => {
      if (thread !== null) finish(true);
    });
  });
}

/** Queues a reply behind what the bot is doing. One that could not be saved waits in the composer. */
async function sendBotReply(ref: ScopedThreadRef, text: string): Promise<void> {
  const release = warmThread(ref);
  try {
    const saved = (await waitForThread(ref))
      ? await enqueueMessage({ ...ref, text, followUp: "queue" })
      : null;
    if (saved !== null) return;
    const draft = readComposerDraft(`${ref.environmentId}:${ref.threadId}`).text;
    queueComposerDraft(ref, mergeSharedText(draft, text), "append");
    alert(mNow(msg("Couldn't send your reply")), "");
  } finally {
    release();
  }
}

function BotNotificationCard(props: { readonly notice: BotInAppNotice }) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const insets = useSafeArea("top", "left", "right");
  const controller = useRootContext();
  const { notice } = props;
  const chat = { environmentId: notice.environmentId, threadId: notice.botThreadId };
  const entry = useBotForThread(chat);
  const pet = useBotPet(notice.environmentId, notice.petId);
  const [shownAtMs] = useState(() => Date.now());
  const petSettled = useDeadlinePassed(shownAtMs + PET_CALL_MS);
  const input = useRef<TextInputRef | null>(null);
  const [initialDraft] = useState(() => (typedReply.noticeId === notice.id ? typedReply.text : ""));
  const [draft, setDraft] = useState(initialDraft);
  const [focused, setFocused] = useState(false);
  // The label of the answer on its way, so its button spins and the others wait.
  const [answering, setAnswering] = useState<string | null>(null);
  const typed = draft.trim() !== "";
  const holding = focused || typed || answering !== null;
  const close = () => closeBotInAppNotice(notice.id);

  // A text input reports no focus of its own, but the keyboard moves with it. Android keeps the
  // focus after Back hides the keyboard, so both must hold.
  useEffect(() => {
    const keyboard = controller.addOnKeyboardInsetChangedListener((inset) =>
      setFocused(inset > 0 && input.current?.isFocused === true),
    );
    return () => keyboard.remove();
  }, [controller]);

  useEffect(() => {
    if (holding) {
      holdBotInAppNotice(notice.id, true);
      return () => holdBotInAppNotice(notice.id, false);
    }
    if (notice.stays) return;
    const timer = setTimeout(() => closeBotInAppNotice(notice.id), BOT_NOTICE_TIMEOUT_MS);
    return () => clearTimeout(timer);
  }, [holding, notice.id, notice.stays]);

  const lastReply = entry?.bot.lastReply;
  const reply =
    lastReply !== undefined && Date.parse(lastReply.at) >= notice.sinceMs ? lastReply.text : null;
  const actions = notice.ask === null ? [] : botAskActions(notice.ask, m);
  const answer = async ({ label, answer: given }: (typeof actions)[number]) => {
    impactHaptic();
    setAnswering(label);
    // It closes itself once the answer went through.
    const sent = await answerBotInAppNotice(notice, given);
    setAnswering(null);
    if (!sent) alert(m(msg("Could not answer")), "");
  };
  const send = (text: string) => {
    const trimmed = text.trim();
    if (trimmed === "") return;
    dismissKeyboard();
    close();
    void answerBotInAppNoticeInWords(notice, trimmed).then((answered) => {
      if (!answered) void sendBotReply(chat, trimmed);
    });
  };

  return (
    <EnterView
      motion={cardEntering}
      motionKey={notice.id}
      layout={{
        position: "absolute",
        top: insets.top + 8,
        left: insets.left + 12,
        right: insets.right + 12,
      }}
    >
      <SwipeAway onDismiss={close}>
        <GlassSurface
          cornerRadius={28}
          solid
          layout={{
            gap: rem(0.75),
            padding: rem(0.75),
          }}
        >
          <View layout={{ flexDirection: "row", alignItems: "center", gap: rem(0.75) }}>
            <BotPetAvatar
              pet={pet}
              state={notice.needsYou ? "needs-you" : "calling"}
              size={44}
              loop={!petSettled}
              motion={petSettled ? "still" : "auto"}
            />
            <View layout={{ flex: 1, minWidth: 0 }}>
              <Text
                fontSize={size("footnote")}
                fontWeight="semibold"
                color={theme.foreground}
                numberOfLines={1}
                ellipsizeMode="tail"
              >
                {notice.name}
              </Text>
              <Text
                fontSize={size("label")}
                color={theme.muted}
                numberOfLines={3}
                ellipsizeMode="tail"
              >
                {notice.notice ?? reply ?? m(msg("Replied in your chat"))}
              </Text>
              {notice.detail === null ? null : (
                <Text
                  fontSize={size("label")}
                  color={theme.foreground}
                  numberOfLines={4}
                  ellipsizeMode="tail"
                >
                  {notice.detail}
                </Text>
              )}
            </View>
          </View>
          {actions.length === 0 ? null : (
            <View layout={{ flexDirection: "row", flexWrap: "wrap", gap: 8 }}>
              {actions.map((action, index) => (
                <Button
                  key={action.label}
                  label={action.label}
                  // A question's choices are equals; else the one that goes ahead is first.
                  tone={index === 0 && notice.ask?.kind !== "question" ? "primary" : "secondary"}
                  compact
                  loading={answering === action.label}
                  disabled={answering !== null && answering !== action.label}
                  onPress={() => void answer(action)}
                />
              ))}
            </View>
          )}
          <View layout={{ flexDirection: "row", alignItems: "center", gap: 8 }}>
            {botTakesReply(notice.ask) ? (
              <TextInput
                ref={input}
                // Only a multiline input reports Return, which sends.
                multiline
                defaultValue={initialDraft}
                placeholder={m(msg`Reply to ${{ name: notice.name }}`)}
                onTextChanged={(change) => {
                  typedReply = { noticeId: notice.id, text: change.text };
                  setDraft(change.text);
                }}
                onBeforeTextChange={(edit) => {
                  if (!edit.proposedText.includes("\n")) return edit.proposedText;
                  if (edit.proposedText.length > edit.text.length + 1) {
                    return edit.proposedText.replace(/\s*\n\s*/gu, " ");
                  }
                  send(edit.text);
                  return edit.text;
                }}
                layout={{
                  flex: 1,
                  minWidth: 0,
                  // Unset, or a multiline input is 120 tall.
                  height: undefined,
                  minHeight: 40,
                  maxHeight: 92,
                  paddingLeft: 14,
                  paddingRight: 14,
                  paddingTop: 10,
                  paddingBottom: 9,
                }}
                style={{ background: theme.inputBackground, cornerRadius: 20 }}
              />
            ) : null}
            <View>
              <Button
                label={
                  typed
                    ? m(msg({ context: "verb, button" })`Send`)
                    : m(
                        msg({
                          context: "verb, opens a bot's chat or the session it is about",
                        })`Open`,
                      )
                }
                tone="secondary"
                compact
                onPress={() => {
                  if (typed) return send(draft);
                  dismissKeyboard();
                  close();
                  openBotChat({
                    environmentId: notice.environmentId,
                    threadId: notice.openThreadId,
                  });
                }}
              />
            </View>
          </View>
        </GlassSurface>
      </SwipeAway>
    </EnterView>
  );
}

/** Follows a sideways swipe and calls `onDismiss` once it carries the card off screen. */
function SwipeAway(props: { readonly onDismiss: () => void; readonly children: ReactNode }) {
  const dismiss = useRef(props.onDismiss);
  useLayoutEffect(() => {
    dismiss.current = props.onDismiss;
  });
  const gestureRecognizers = useMemo(() => {
    const pan = new PanGestureRecognizer();
    pan.maximumNumberOfTouches = 1;
    pan.gestureRecognizerShouldBegin = (recognizer, view) => {
      const velocity = recognizer.velocity(view.parent ?? view);
      return Math.abs(velocity.x) > Math.abs(velocity.y);
    };
    pan.onPan = (recognizer, view) => {
      const parent = view.parent ?? view;
      const { x } = recognizer.translation(parent);
      const settle = (to: number) => {
        if (isReduceMotionEnabled()) return view.setTranslation(to, 0, 0);
        view
          .animate(SWIPE_SECONDS, AnimationCurve.EaseOut, () => view.setTranslation(to, 0, 0))
          .startAnimation();
      };
      switch (recognizer.state) {
        case GestureRecognizerState.Changed:
          view.setTranslation(x, 0, 0);
          break;
        case GestureRecognizerState.Ended: {
          const { width } = view.getFrame();
          const speed = recognizer.velocity(parent).x;
          if (Math.abs(x) <= width * 0.25 && (Math.abs(speed) <= 800 || x * speed <= 0)) {
            settle(0);
            break;
          }
          settle(Math.sign(x || speed) * (width + 24));
          setTimeout(() => dismiss.current(), SWIPE_SECONDS * 1000);
          break;
        }
        case GestureRecognizerState.Cancelled:
        case GestureRecognizerState.Failed:
          settle(0);
          break;
      }
    };
    return [pan];
  }, []);
  return <View gestureRecognizers={gestureRecognizers}>{props.children}</View>;
}
