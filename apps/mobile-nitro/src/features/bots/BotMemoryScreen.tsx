import { useAtomValue } from "@effect/atom-react";
import { formatCompactRelativeTime } from "@t3tools/client-runtime/relative-time";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { BotMemoryNote } from "@t3tools/contracts/bot";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { useEffect, useRef, useState } from "react";
import { useRoute } from "nitro-ui-navigation";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { preferencesAtom, savePreferences } from "../../state/preferences.ts";
import { useEnvironmentQuery } from "../../state/query.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { Pressable } from "../../ui/Pressable.tsx";
import { SwipeActions } from "../../ui/SwipeActions.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { impactHaptic } from "../../ui/uikit.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotLoadState } from "./BotLoadState.tsx";
import { BotMemoryNoteSheet } from "./BotMemoryNoteSheet.tsx";
import { BotPage } from "./BotPage.tsx";
import { BotProfilePageList, CARD_ROW_LAYOUT, CardRow } from "./BotProfilePageList.tsx";
import { useRouteBot } from "./botRoutes.ts";
import { showUndoToast } from "./botUndoToast.ts";

const NO_PERMISSION_ATOM = Atom.make(false);

/** The open note sheet: a new note when `note` is null, opening with `text`. */
interface NoteSheet {
  readonly note: BotMemoryNote | null;
  readonly text: string;
}

export function BotMemoryScreen() {
  const m = useMessages();
  const params = useRoute().params as BotRouteParams;
  const known = useRouteBot(params) !== null;
  const canOperate = useAtomValue(
    known
      ? serverEnvironment.addBotMemory.permissionAtom(params.environmentId)
      : NO_PERMISSION_ATOM,
  );
  const [sheet, setSheet] = useState<NoteSheet | null>(null);
  return (
    <BotPage
      params={params}
      title={() => m(msg("Memory"))}
      actions={() => ({
        items: canOperate ? [{ id: "add", title: m(msg("Add note")), systemImage: "plus" }] : [],
        onSelect: () => setSheet({ note: null, text: "" }),
      })}
      scrolls
    >
      {(entry) => (
        <BotMemoryBody entry={entry} canOperate={canOperate} sheet={sheet} setSheet={setSheet} />
      )}
    </BotPage>
  );
}

/** The undo toast for a deleted note, for five seconds or until this page closes. */
function useDeletedNoteToast(restore: (text: string) => void) {
  const m = useMessages();
  const hide = useRef(() => {});
  useEffect(() => () => hide.current(), []);
  return (text: string) => {
    hide.current = showUndoToast(m(msg("Note deleted")), m(msg("Undo")), () => restore(text));
  };
}

function BotMemoryBody(props: {
  readonly entry: EnvironmentBot;
  readonly canOperate: boolean;
  readonly sheet: NoteSheet | null;
  readonly setSheet: (update: (current: NoteSheet | null) => NoteSheet | null) => void;
}) {
  const { entry, canOperate, sheet, setSheet } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const memoryAtom = serverEnvironment.botMemory({
    environmentId: entry.environmentId,
    input: { botId: entry.bot.id },
  });
  const memory = useEnvironmentQuery(memoryAtom);
  const swipeLearned = useAtomValue(preferencesAtom, (prefs) => prefs.botNoteSwipeLearned);

  const add = async (text: string) => {
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.addBotMemory, {
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, text },
    });
    if (result._tag === "Success") memory.refresh();
    else alertBotFailure(m(msg("Could not add the note")), result, m);
    return result._tag === "Success";
  };
  const update = async (note: BotMemoryNote, text: string) => {
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.updateBotMemory, {
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, noteId: note.id, text },
    });
    if (result._tag === "Success") memory.refresh();
    else alertBotFailure(m(msg("Could not save the note")), result, m);
    return result._tag === "Success";
  };
  const save = async (note: BotMemoryNote | null, text: string) => {
    const saved = await (note === null ? add(text) : update(note, text));
    // A sheet swiped away while it saved comes back when the save fails, so the text is not lost.
    if (!saved) setSheet((current) => current ?? { note, text });
    return saved;
  };
  const showDeleted = useDeletedNoteToast((text) => void add(text));
  const remove = async (note: BotMemoryNote) => {
    impactHaptic();
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.deleteBotMemory, {
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, noteId: note.id },
    });
    if (result._tag !== "Success") {
      alertBotFailure(m(msg("Could not delete the note")), result, m);
      return false;
    }
    memory.refresh();
    if (!swipeLearned) void savePreferences({ botNoteSwipeLearned: true });
    showDeleted(note.text);
    return true;
  };

  const notes = memory.data?.notes ?? [];
  return (
    <View layout={{ flex: 1 }}>
      <BotProfilePageList query={memoryAtom} gap={0}>
        {memory.error !== null || memory.data === null ? (
          <View key="load" layout={{ paddingBottom: rem(0.75) }}>
            <BotLoadState query={memory} />
          </View>
        ) : null}
        {memory.data !== null && notes.length === 0 ? (
          <ListMessage
            key="empty"
            icon="brain"
            title={m(msg("No notes yet"))}
            detail={m(msg("What the bot remembers between chats shows up here."))}
            {...(canOperate
              ? {
                  actionLabel: m(msg("Add note")),
                  onAction: () => setSheet(() => ({ note: null, text: "" })),
                }
              : {})}
          />
        ) : null}
        {notes.map((note, index) => (
          <CardRow key={note.id} first={index === 0} last={index === notes.length - 1}>
            <MemoryNoteRow
              note={note}
              canOperate={canOperate}
              onEdit={() => setSheet(() => ({ note, text: note.text }))}
              onDelete={() => remove(note)}
            />
          </CardRow>
        ))}
        {notes.length > 0 && canOperate && !swipeLearned ? (
          <Text
            key="footer"
            fontSize={size("footnote")}
            color={theme.muted}
            numberOfLines={0}
            layout={{ paddingLeft: rem(1), paddingRight: rem(1), paddingTop: rem(0.5) }}
          >
            {m(msg("Swipe a note left to delete it."))}
          </Text>
        ) : null}
      </BotProfilePageList>
      {sheet === null ? null : (
        <BotMemoryNoteSheet
          saved={sheet.note?.text ?? null}
          initialText={sheet.text}
          onSave={(text) => save(sheet.note, text)}
          // A save that ends after its sheet was swiped away must not close one opened since.
          onClose={() => setSheet((current) => (current === sheet ? null : current))}
        />
      )}
    </View>
  );
}

function MemoryNoteRow(props: {
  readonly note: BotMemoryNote;
  readonly canOperate: boolean;
  readonly onEdit: () => void;
  readonly onDelete: () => Promise<boolean>;
}) {
  const { note } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const nowMs = useNowMinuteMs();
  const content = (
    <>
      <Text fontSize={size("body")} color={theme.foreground} numberOfLines={0}>
        {note.text}
      </Text>
      <Text fontSize={size("caption")} color={theme.muted}>
        {formatCompactRelativeTime(note.updatedAt, m, nowMs)}
      </Text>
    </>
  );
  if (!props.canOperate) return <View layout={CARD_ROW_LAYOUT}>{content}</View>;
  const deleteLabel = m(msg("Delete"));
  return (
    <SwipeActions
      actions={[
        {
          id: "delete",
          title: deleteLabel,
          accessibilityLabel: deleteLabel,
          systemImage: "trash",
          tone: "danger",
        },
      ]}
      resetKey={note.id}
      background={theme.groupedCard}
      onAction={props.onDelete}
    >
      <Pressable onPress={props.onEdit} layout={CARD_ROW_LAYOUT}>
        {content}
      </Pressable>
    </SwipeActions>
  );
}
