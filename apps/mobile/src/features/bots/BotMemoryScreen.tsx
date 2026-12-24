import { useAtomValue } from "@effect/atom-react";
import type { StaticScreenProps } from "@react-navigation/native";
import { BOT_MEMORY_NOTE_MAX_LENGTH, type BotMemoryNote } from "@t3tools/contracts/bot";
import * as Haptics from "../../lib/haptics";
import { useGT, useMessages } from "gt-react-native";
import { useRef, useState } from "react";
import { Pressable, ScrollView, View } from "react-native";
import ReanimatedSwipeable, {
  type SwipeableMethods,
} from "react-native-gesture-handler/ReanimatedSwipeable";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { RelativeTime } from "../../components/RelativeTime";
import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import { EmptyState } from "../../components/ui/EmptyState";
import { FloatingActionButton } from "../../components/ui/FloatingActionButton";
import { ListSection } from "../../components/ui/ListSection";
import { RefreshControl } from "../../components/ui/RefreshControl";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import { Sheet } from "../../components/ui/Sheet";
import { Toast } from "../../components/ui/Toast";
import type { EnvironmentBot } from "../../state/bots";
import { useEnvironmentQuery } from "../../state/query";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { usePullToRefresh } from "../../state/use-pull-to-refresh";
import { alertBotFailure } from "./botFailureAlert";
import { BotTextField } from "./BotFormFields";
import { BotLoadState } from "./BotLoadState";
import { BotPage } from "./BotPage";
import type { BotRouteParams } from "./botRoutes";

const UNDO_MS = 5_000;

export function BotMemoryScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Memory`} scrolls>
      {(entry) => <BotMemoryBody entry={entry} />}
    </BotPage>
  );
}

function BotMemoryBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const { entry } = props;
  const insets = useSafeAreaInsets();
  const memoryAtom = serverEnvironment.botMemory({
    environmentId: entry.environmentId,
    input: { botId: entry.bot.id },
  });
  const memory = useEnvironmentQuery(memoryAtom);
  const pull = usePullToRefresh(memoryAtom);
  const canOperate = useAtomValue(
    serverEnvironment.addBotMemory.permissionAtom(entry.environmentId),
  );
  const addNote = useAtomCommand(serverEnvironment.addBotMemory, "bot memory add");
  const updateNote = useAtomCommand(serverEnvironment.updateBotMemory, "bot memory edit");
  const deleteNote = useAtomCommand(serverEnvironment.deleteBotMemory, "bot memory delete");
  const [removed, setRemoved] = useState<{ readonly text: string; readonly at: number } | null>(
    null,
  );
  // The open note sheet, for a new note when `note` is null.
  const [sheet, setSheet] = useState<{ readonly note: BotMemoryNote | null } | null>(null);

  const add = async (text: string) => {
    const result = await addNote({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, text },
    });
    if (result._tag === "Success") memory.refresh();
    else alertBotFailure(gt`Could not add the note`, result, m);
    return result._tag === "Success";
  };
  const save = async (note: BotMemoryNote | null, text: string) => {
    if (note === null) return add(text);
    const result = await updateNote({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, noteId: note.id, text },
    });
    if (result._tag === "Success") memory.refresh();
    else alertBotFailure(gt`Could not save the note`, result, m);
    return result._tag === "Success";
  };
  const remove = async (note: BotMemoryNote) => {
    void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
    const result = await deleteNote({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, noteId: note.id },
    });
    if (result._tag !== "Success") {
      alertBotFailure(gt`Could not delete the note`, result, m);
      return;
    }
    memory.refresh();
    const at = Date.now();
    setRemoved({ text: note.text, at });
    setTimeout(() => setRemoved((current) => (current?.at === at ? null : current)), UNDO_MS);
  };

  const notes = memory.data?.notes ?? [];
  return (
    <View className="flex-1">
      <ScreenScrollView
        contentInsetAdjustmentBehavior="automatic"
        contentContainerClassName="gap-3 px-4 pt-3"
        contentContainerStyle={{ paddingBottom: insets.bottom + 112 }}
        refreshControl={
          <RefreshControl refreshing={pull.refreshing} onRefresh={() => void pull.onRefresh()} />
        }
      >
        <BotLoadState query={memory} />
        {memory.data !== null && notes.length === 0 ? (
          <EmptyState
            variant="plain"
            title={gt`No notes yet`}
            detail={gt`What the bot remembers between chats shows up here.`}
          />
        ) : null}
        {notes.length > 0 ? (
          <ListSection footer={canOperate ? gt`Swipe a note left to delete it.` : undefined}>
            {notes.map((note, index) => (
              <MemoryNoteRow
                key={note.id}
                note={note}
                first={index === 0}
                canOperate={canOperate}
                onEdit={() => setSheet({ note })}
                onDelete={() => void remove(note)}
              />
            ))}
          </ListSection>
        ) : null}
      </ScreenScrollView>
      {canOperate ? (
        <FloatingActionButton
          label={gt`Add note`}
          icon="plus"
          variant="large"
          tone="primary"
          className="absolute right-4"
          style={{ bottom: insets.bottom + 16 }}
          onPress={() => setSheet({ note: null })}
        />
      ) : null}
      {removed === null ? null : (
        <View className="absolute inset-x-4" style={{ bottom: insets.bottom + 92 }}>
          <Toast
            message={gt`Note deleted`}
            singleLine
            action={{
              label: gt`Undo`,
              onPress: () => {
                setRemoved(null);
                void add(removed.text);
              },
            }}
            onDismiss={() => setRemoved(null)}
          />
        </View>
      )}
      {sheet === null ? null : (
        <MemoryNoteSheet
          note={sheet.note}
          onSave={(text) => save(sheet.note, text)}
          onClose={() => setSheet(null)}
        />
      )}
    </View>
  );
}

/** Writes a new note or edits one, in a field tall enough to read a long note whole. */
function MemoryNoteSheet(props: {
  readonly note: BotMemoryNote | null;
  readonly onSave: (text: string) => Promise<boolean>;
  readonly onClose: () => void;
}) {
  const gt = useGT();
  const [text, setText] = useState(props.note?.text ?? "");
  const [saving, setSaving] = useState(false);
  const trimmed = text.trim();
  const submit = async () => {
    if (trimmed === props.note?.text) {
      props.onClose();
      return;
    }
    setSaving(true);
    const saved = await props.onSave(trimmed);
    setSaving(false);
    // A failed save keeps the sheet open so the text is not lost.
    if (saved) props.onClose();
  };
  return (
    <Sheet
      title={props.note === null ? gt`New note` : gt`Edit note`}
      onClose={props.onClose}
      dismissDisabled={saving}
    >
      <ScrollView
        contentInsetAdjustmentBehavior="automatic"
        keyboardShouldPersistTaps="handled"
        contentContainerClassName="gap-4 px-4 pt-2 pb-8"
      >
        <ListSection>
          <BotTextField
            label={gt({ context: "noun, something a bot remembers" })`Note`}
            value={text}
            onChange={setText}
            maxLength={BOT_MEMORY_NOTE_MAX_LENGTH}
            placeholder={gt`Something it should remember`}
            multiline
            autoFocus
            disabled={saving}
          />
        </ListSection>
        <Button
          label={props.note === null ? gt`Add` : gt`Save`}
          tone="primary"
          fullWidth
          loading={saving}
          disabled={trimmed === ""}
          onPress={() => void submit()}
        />
      </ScrollView>
    </Sheet>
  );
}

function MemoryNoteRow(props: {
  readonly note: BotMemoryNote;
  readonly first: boolean;
  readonly canOperate: boolean;
  readonly onEdit: () => void;
  readonly onDelete: () => void;
}) {
  const gt = useGT();
  const swipeable = useRef<SwipeableMethods>(null);
  const row = (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={props.note.text}
      accessibilityHint={props.canOperate ? gt`Double tap to edit.` : undefined}
      accessibilityActions={props.canOperate ? [{ name: "delete", label: gt`Delete` }] : []}
      onAccessibilityAction={(event) => {
        if (event.nativeEvent.actionName === "delete") props.onDelete();
      }}
      disabled={!props.canOperate}
      onPress={props.onEdit}
      android_ripple={{ color: "rgba(127,127,127,0.15)" }}
      className={
        props.first
          ? "gap-1 bg-grouped-card px-4 py-3"
          : "gap-1 border-t border-border-subtle bg-grouped-card px-4 py-3"
      }
    >
      <Text className="text-base text-foreground">{props.note.text}</Text>
      <Text className="text-xs text-foreground-muted">
        <RelativeTime timestamp={props.note.updatedAt} />
      </Text>
    </Pressable>
  );
  if (!props.canOperate) return row;
  return (
    <ReanimatedSwipeable
      friction={1.4}
      rightThreshold={72}
      overshootRight={false}
      renderRightActions={() => (
        <View className="w-24 items-center justify-center bg-danger">
          <SymbolView name="trash" size={20} tintColorClassName="accent-white" type="monochrome" />
        </View>
      )}
      ref={swipeable}
      onSwipeableOpen={() => {
        swipeable.current?.close();
        props.onDelete();
      }}
    >
      {row}
    </ReanimatedSwipeable>
  );
}
