import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotOkCard } from "@t3tools/contracts/bot";
import type { ScopedThreadRef } from "@t3tools/contracts/environment";
import { msg } from "gt-i18n";
import { useState } from "react";
import { Text, View } from "nitro-ui-renderer";

import { useFormattingLocale, useMessages } from "../../i18n/messages.ts";
import { useBotCare } from "../../state/botStatus.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Button } from "../../ui/Button.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { useTextRoles } from "../../ui/typography.ts";
import { impactHaptic } from "../../ui/uikit.ts";
import { useThreadLinkPress } from "../thread/MessageMarkdown.tsx";
import { BUBBLE_RADIUS } from "./botChatContext.ts";
import { alertBotFailure } from "./botFailureAlert.ts";
import { clockTime, dateFormatter } from "./chatTime.ts";

// A stored wall time names no date or zone, so it is formatted in UTC where nothing shifts it.
function useRoutineLabel(routine: NonNullable<BotOkCard["routine"]>): string {
  const m = useMessages();
  const locale = useFormattingLocale();
  const [hours, minutes] = routine.timeOfDay.split(":").map(Number);
  const time = dateFormatter(locale, "time-utc", {
    hour: "numeric",
    minute: "2-digit",
    timeZone: "UTC",
  }).format(new Date(Date.UTC(2000, 0, 1, hours ?? 9, minutes ?? 0)));
  const weekdays = [...new Set(routine.weekdays ?? [])].sort((a, b) => a - b);
  if (weekdays.length === 0 || weekdays.length === 7) return m(msg`Every day at ${{ time }}`);
  const weekday = dateFormatter(locale, "weekday-short-utc", { weekday: "short", timeZone: "UTC" });
  // 2024-01-07 was a Sunday.
  const days = weekdays.map((day) => weekday.format(new Date(Date.UTC(2024, 0, 7 + day))));
  return m(msg`${{ days: days.join(", ") }} at ${{ time }}`);
}

function RoutineLine(props: { readonly routine: NonNullable<BotOkCard["routine"]> }) {
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <Text fontSize={size("footnote")} color={theme.secondary} numberOfLines={0}>
      {useRoutineLabel(props.routine)}
    </Text>
  );
}

/** An action the bot prepared: one tap to do it or not, then how the user answered. */
export function OkCard(props: {
  readonly card: BotOkCard;
  readonly environmentId: EnvironmentId;
  readonly threadRef: ScopedThreadRef;
  /** As wide as its page, where it is no bubble. */
  readonly fullWidth?: boolean;
}) {
  const { card, environmentId } = props;
  const theme = useTheme();
  const size = useTextRoles();
  const m = useMessages();
  const locale = useFormattingLocale();
  const openLink = useThreadLinkPress(props.threadRef);
  const canAnswer = useAtomValue(serverEnvironment.answerBotOk.permissionAtom(environmentId));
  const canUndo = useBotCare(environmentId) && canAnswer && card.status === "declined";
  // The answer on its way, so its button spins and the other waits.
  const [answering, setAnswering] = useState<"approve" | "decline" | "undo" | null>(null);
  const answer = async (approve: boolean) => {
    impactHaptic();
    setAnswering(approve ? "approve" : "decline");
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.answerBotOk, {
      environmentId,
      input: { botId: card.botId, cardId: card.id, approve },
    });
    setAnswering(null);
    alertBotFailure(approve ? m(msg("Could not do it")) : m(msg("Could not answer")), result, m);
  };
  const undo = async () => {
    setAnswering("undo");
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.undoBotOk, {
      environmentId,
      input: { botId: card.botId, cardId: card.id },
    });
    setAnswering(null);
    alertBotFailure(m(msg("Could not undo")), result, m);
  };
  const time = card.answeredAt === null ? "" : clockTime(locale, new Date(card.answeredAt));
  const outcome =
    card.status === "approved"
      ? card.routine === undefined
        ? m(msg`You approved · ${{ time }}`)
        : m(msg`Routine made · ${{ time }}`)
      : card.status === "declined"
        ? m(msg`You said not now · ${{ time }}`)
        : null;
  const { link } = card;
  return (
    <View
      layout={{
        gap: 4,
        padding: 16,
        borderWidth: 1,
        ...(props.fullWidth === true ? {} : { maxWidth: "85%" }),
      }}
      style={{ background: theme.card, borderColor: theme.border, cornerRadius: BUBBLE_RADIUS }}
    >
      <Text
        fontSize={size("body")}
        fontWeight="semibold"
        color={theme.foreground}
        numberOfLines={0}
      >
        {card.title}
      </Text>
      {card.routine === undefined ? null : <RoutineLine routine={card.routine} />}
      {card.detail === undefined ? null : (
        <Text fontSize={size("footnote")} color={theme.foreground} numberOfLines={0}>
          {card.detail}
        </Text>
      )}
      {link === undefined ? null : (
        <Pressable
          onPress={() => openLink(link)}
          layout={{
            alignSelf: "flex-start",
            minWidth: MIN_TOUCH_TARGET,
            minHeight: MIN_TOUCH_TARGET,
            justifyContent: "center",
          }}
        >
          <Text fontSize={size("footnote")} fontWeight="medium" color={theme.primaryText}>
            {m(msg({ context: "verb, opens a link" })`Open`)}
          </Text>
        </Pressable>
      )}
      {outcome !== null || !canAnswer ? (
        <View layout={{ flexDirection: "row", flexWrap: "wrap", alignItems: "center", gap: 8 }}>
          <Text
            fontSize={size("caption")}
            color={theme.secondary}
            numberOfLines={0}
            layout={{ flexShrink: 1, marginTop: 4 }}
          >
            {outcome ?? m(msg("Waiting for an OK"))}
          </Text>
          {canUndo ? (
            <Button
              label={m(msg("Undo"))}
              tone="text"
              loading={answering === "undo"}
              onPress={() => void undo()}
            />
          ) : null}
        </View>
      ) : (
        <View layout={{ flexDirection: "row", flexWrap: "wrap", gap: 8, marginTop: 10 }}>
          <View layout={{ flexGrow: 2 }}>
            <Button
              label={m(msg("Do it"))}
              tone="primary"
              fullWidth
              loading={answering === "approve"}
              disabled={answering === "decline"}
              onPress={() => void answer(true)}
            />
          </View>
          <View layout={{ flexGrow: 1 }}>
            <Button
              label={m(msg("Not now"))}
              fullWidth
              loading={answering === "decline"}
              disabled={answering === "approve"}
              onPress={() => void answer(false)}
            />
          </View>
        </View>
      )}
    </View>
  );
}
