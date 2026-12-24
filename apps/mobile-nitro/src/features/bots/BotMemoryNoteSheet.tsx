import { BOT_MEMORY_NOTE_MAX_LENGTH } from "@t3tools/contracts/bot";
import { msg, part, plural } from "gt-i18n";
import { type ReactNode, useLayoutEffect, useState } from "react";
import { NativeStackHost, NavigationStack, StackScreen } from "nitro-ui-navigation";
import { Text, type TextInputRef, useRootContext, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { PresentedGroup } from "../../navigation/createSheetStackNavigator.tsx";
import { Button } from "../../ui/Button.tsx";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { TextInput } from "../../ui/TextInput.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";

// Shows a note of the longest length whole on most phones; the field scrolls past that.
const NOTE_FIELD_HEIGHT = 240;

// Module-level, so the field is focused when it mounts and not again on each render.
function focusOnMount(input: TextInputRef | null) {
  input?.focus();
}

/** What an edit leaves in the field: text typed or pasted at the end is cut at the cap. */
function withinNoteLimit(edit: { readonly text: string; readonly proposedText: string }) {
  if (edit.proposedText.length <= BOT_MEMORY_NOTE_MAX_LENGTH) return edit.proposedText;
  return edit.proposedText.startsWith(edit.text)
    ? edit.proposedText.slice(0, BOT_MEMORY_NOTE_MAX_LENGTH)
    : edit.text;
}

/** Writes a new note or edits one, in a field tall enough to read a long note whole. */
export function BotMemoryNoteSheet(props: {
  /** The saved text being edited; null writes a new note. */
  readonly saved: string | null;
  /** What the field opens with. */
  readonly initialText: string;
  /** Resolves whether the note was saved; a failed save keeps the sheet open. */
  readonly onSave: (text: string) => Promise<boolean>;
  readonly onClose: () => void;
}) {
  const m = useMessages();
  return (
    <PresentedGroup presentation="formSheet" detents={[]} onDismiss={props.onClose}>
      <SheetScreen title={props.saved === null ? m(msg("New note")) : m(msg("Edit note"))}>
        <NoteForm {...props} />
      </SheetScreen>
    </PresentedGroup>
  );
}

/** One screen under its own bar, which gets the sheet's close button. */
function SheetScreen(props: { readonly title: string; readonly children: ReactNode }) {
  const parent = useRootContext();
  const [stack] = useState(() => new NavigationStack());
  useLayoutEffect(() => {
    stack.attachTo(parent);
    return () => stack.removeFromParent();
  }, [stack, parent]);
  return (
    <NativeStackHost stack={stack} layout={{ flex: 1 }}>
      <StackScreen
        title={props.title}
        headerShown
        headerTintColor={undefined}
        presentation="card"
        sharedElementId={undefined}
        sheetAllowedDetents={undefined}
        sheetInitialDetentIndex={undefined}
        sheetGrabberVisible={undefined}
        sheetCornerRadius={undefined}
        tabBarImage={undefined}
        tabBarSFSymbol={undefined}
        tabBarBadge={undefined}
      >
        {props.children}
      </StackScreen>
    </NativeStackHost>
  );
}

function NoteForm(props: Parameters<typeof BotMemoryNoteSheet>[0]) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const [text, setText] = useState(props.initialText);
  const [saving, setSaving] = useState(false);
  const trimmed = text.trim();
  const count = BOT_MEMORY_NOTE_MAX_LENGTH - text.length;
  const submit = async () => {
    if (trimmed === props.saved) {
      props.onClose();
      return;
    }
    setSaving(true);
    const saved = await props.onSave(trimmed);
    setSaving(false);
    if (saved) props.onClose();
  };
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.sheetSolid }}>
      <ScrollPage
        lazy
        gap={rem(1)}
        paddingTop={8}
        paddingBottom={rem(2)}
        paddingHorizontal={rem(1)}
        background={theme.sheetSolid}
      >
        <GroupedSection key="note">
          <View
            layout={{
              gap: 6,
              paddingLeft: rem(1),
              paddingRight: rem(1),
              paddingTop: rem(0.75),
              paddingBottom: rem(0.75),
            }}
          >
            <Text fontSize={size("footnote")} color={theme.muted}>
              {m(msg({ context: "noun, something a bot remembers" })`Note`)}
            </Text>
            <TextInput
              ref={focusOnMount}
              multiline
              defaultValue={props.initialText}
              placeholder={m(msg("Something it should remember"))}
              onBeforeTextChange={(edit) => (saving ? edit.text : withinNoteLimit(edit))}
              onTextChanged={(change) => setText(change.text)}
              layout={{ height: NOTE_FIELD_HEIGHT }}
            />
            {count > BOT_MEMORY_NOTE_MAX_LENGTH / 10 ? null : (
              <Text fontSize={size("caption")} color={theme.muted}>
                {m(
                  msg`${plural({ count }, { one: part`${{ count }} left`, other: part`${{ count }} left` })}`,
                )}
              </Text>
            )}
          </View>
        </GroupedSection>
        <Button
          key="save"
          label={props.saved === null ? m(msg("Add")) : m(msg("Save"))}
          tone="primary"
          fullWidth
          loading={saving}
          disabled={trimmed === ""}
          onPress={() => void submit()}
        />
      </ScrollPage>
    </View>
  );
}
