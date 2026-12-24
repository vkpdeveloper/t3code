import { useAtomValue } from "@effect/atom-react";
import { botAskActions, botTakesReply } from "@t3tools/client-runtime/bot-notices";
import { CommandId, MessageId } from "@t3tools/contracts/baseSchemas";
import { BOT_PET_FRAMES_PER_STATE } from "@t3tools/contracts/botPets";
import { useGT, useMessages } from "gt-react-native";
import { useEffect, useState } from "react";
import { Platform, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { AppTextInput } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { Toast } from "../../components/ui/Toast";
import { useDeadlinePassed } from "../../lib/clock";
import * as Haptics from "../../lib/haptics";
import { uuidv4 } from "../../lib/uuid";
import { useBotForThread } from "../../state/bots";
import { enqueueThreadOutboxMessage } from "../../state/thread-outbox";
import { threadDeepLink } from "../agent-awareness/notificationPayload";
import {
  answerBotInAppNotice,
  answerBotInAppNoticeInWords,
  type BotInAppNotice,
  botInAppNoticeAtom,
  closeBotInAppNotice,
  holdBotInAppNotice,
} from "./botInAppNotices";
import { BotPetAvatar } from "./BotPetAvatar";
import { PET_FRAME_MS } from "./petTicker";
import { useBotPet } from "./petSprites";

// Long enough to read a few lines and start a reply; typing or an answer on its way holds it open.
const BOT_NOTICE_TIMEOUT_MS = 12_000;
// The pet calls three times, then holds still.
const PET_CALL_MS = PET_FRAME_MS * BOT_PET_FRAMES_PER_STATE * 3;

/** The card a bot raises at the top of the screen while its chat is not open. */
export function BotNotificationHost(props: { readonly onOpen: (path: string) => void }) {
  const notice = useAtomValue(botInAppNoticeAtom);
  if (notice === null) return null;
  return <BotNotificationCard key={notice.id} notice={notice} onOpen={props.onOpen} />;
}

function BotNotificationCard(props: {
  readonly notice: BotInAppNotice;
  readonly onOpen: (path: string) => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const insets = useSafeAreaInsets();
  const { notice } = props;
  const entry = useBotForThread({
    environmentId: notice.environmentId,
    threadId: notice.botThreadId,
  });
  const pet = useBotPet(notice.environmentId, notice.petId);
  const [shownAtMs] = useState(() => Date.now());
  const petSettled = useDeadlinePassed(shownAtMs + PET_CALL_MS);
  const [draft, setDraft] = useState("");
  const [focused, setFocused] = useState(false);
  // The label of the answer on its way, so its button spins and the others wait.
  const [answering, setAnswering] = useState<string | null>(null);
  const holding = focused || draft.trim() !== "" || answering !== null;
  const close = () => closeBotInAppNotice(notice.id);

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- closes the card on a timer; while the user types a reply it holds instead, so a newer notice waits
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
  const text = notice.notice ?? reply ?? gt`Replied in your chat`;
  const actions = notice.ask === null ? [] : botAskActions(notice.ask, m);
  const answer = async ({ label, answer: given }: (typeof actions)[number]) => {
    void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
    setAnswering(label);
    // It closes itself once the answer went through.
    const sent = await answerBotInAppNotice(notice, given);
    setAnswering(null);
    if (!sent) Dialog.alert(gt`Could not answer`);
  };
  const send = async () => {
    const trimmed = draft.trim();
    if (trimmed === "") return;
    close();
    if (await answerBotInAppNoticeInWords(notice, trimmed)) return;
    enqueueThreadOutboxMessage({
      environmentId: notice.environmentId,
      threadId: notice.botThreadId,
      messageId: MessageId.make(uuidv4()),
      commandId: CommandId.make(uuidv4()),
      text: trimmed,
      attachments: [],
      dispatchMode: "queue",
      createdAt: new Date().toISOString(),
    }).catch(() => Dialog.alert(gt`Couldn't send your reply`));
  };

  return (
    <View
      pointerEvents="box-none"
      className="absolute inset-x-0 top-0"
      style={{
        paddingTop: insets.top + 8,
        paddingLeft: insets.left + 12,
        paddingRight: insets.right + 12,
      }}
    >
      <Toast
        dismissMode="swipe"
        onDismiss={close}
        message={notice.name}
        description={notice.detail === null ? text : `${text}\n${notice.detail}`}
        descriptionLines={notice.detail === null ? 3 : 5}
        leading={
          <View className={Platform.OS === "ios" ? "pl-2" : undefined}>
            <BotPetAvatar
              pet={pet}
              state={notice.needsYou ? "needs-you" : "calling"}
              size={44}
              loop={!petSettled}
              motion={petSettled ? "still" : "auto"}
            />
          </View>
        }
        footer={
          <View className="gap-2">
            {actions.length === 0 ? null : (
              <View className="flex-row flex-wrap gap-2">
                {actions.map((action, index) => (
                  <Button
                    key={action.label}
                    label={action.label}
                    // A question's choices are equals; else the one that goes ahead is first.
                    tone={index === 0 && notice.ask?.kind !== "question" ? "primary" : "secondary"}
                    size="compact"
                    loading={answering === action.label}
                    disabled={answering !== null}
                    onPress={() => void answer(action)}
                  />
                ))}
              </View>
            )}
            <View className="flex-row items-center gap-2">
              {botTakesReply(notice.ask) ? (
                <AppTextInput
                  className="min-h-10 flex-1 rounded-full py-2 text-sm"
                  value={draft}
                  onChangeText={setDraft}
                  onFocus={() => setFocused(true)}
                  onBlur={() => setFocused(false)}
                  placeholder={gt`Reply to ${{ name: notice.name }}`}
                  accessibilityLabel={gt`Reply to ${{ name: notice.name }}`}
                  returnKeyType="send"
                  submitBehavior="blurAndSubmit"
                  onSubmitEditing={() => void send()}
                />
              ) : null}
              {draft.trim() === "" ? (
                <Button
                  label={gt({
                    context: "verb, opens a bot's chat or the session it is about",
                  })`Open`}
                  tone="secondary"
                  size="compact"
                  onPress={() => {
                    close();
                    props.onOpen(threadDeepLink(notice.environmentId, notice.openThreadId));
                  }}
                />
              ) : (
                <Button
                  label={gt({ context: "verb, button" })`Send`}
                  tone="primary"
                  size="compact"
                  onPress={() => void send()}
                />
              )}
            </View>
          </View>
        }
      />
    </View>
  );
}
