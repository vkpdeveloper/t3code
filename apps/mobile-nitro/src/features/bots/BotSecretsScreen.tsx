import { useAtomValue } from "@effect/atom-react";
import { formatRelativeTimeSentence, updatedAgo } from "@t3tools/client-runtime/relative-time";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { BotSecretSummary } from "@t3tools/contracts/botSecrets";
import { msg } from "gt-i18n";
import { useRef, useState } from "react";
import { useRoute } from "nitro-ui-navigation";
import { Text, type TextInputRef, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { botSecretEnvironment } from "../../state/botSecrets.ts";
import { environmentQueryError, useEnvironmentQuery } from "../../state/query.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { Button } from "../../ui/Button.tsx";
import { useAppearanceTypography } from "../../ui/fonts.ts";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { MenuOverlay } from "../../ui/MenuButton.tsx";
import { TextInput } from "../../ui/TextInput.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { rem, useTextRoles } from "../../ui/typography.ts";
import { confirm, dismissKeyboard, promptSecrets } from "../../ui/uikit.ts";
import { Note } from "../settings/controls.tsx";
import { useNowMinuteMs } from "../usage/UsageLimits.tsx";
import { BotLoadState } from "./BotLoadState.tsx";
import { BotPage } from "./BotPage.tsx";
import { BotProfilePageList } from "./BotProfilePageList.tsx";

export function BotSecretsScreen() {
  const m = useMessages();
  return (
    <BotPage params={useRoute().params as BotRouteParams} title={() => m(msg("Secrets"))} scrolls>
      {(entry) => <BotSecretsBody entry={entry} />}
    </BotPage>
  );
}

/** A bot's secrets by name. Values go in and never come back out. */
function BotSecretsBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const secrets = useEnvironmentQuery(
    botSecretEnvironment.list({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id },
    }),
  );
  const canOperate = useAtomValue(botSecretEnvironment.set.permissionAtom(entry.environmentId));
  const list = secrets.data?.secrets ?? [];
  return (
    <BotProfilePageList query={null} gap={rem(1.25)}>
      {secrets.error !== null || secrets.data === null ? (
        <BotLoadState key="load" query={secrets} />
      ) : null}
      {list.length > 0 ? (
        <GroupedSection key="secrets">
          {list.map((secret) => (
            <SecretRow key={secret.name} entry={entry} secret={secret} canOperate={canOperate} />
          ))}
        </GroupedSection>
      ) : null}
      {canOperate ? (
        <AddSecretForm key="add" entry={entry} />
      ) : secrets.data !== null && list.length === 0 ? (
        <Note key="empty">{m(msg("No secrets yet."))}</Note>
      ) : null}
    </BotProfilePageList>
  );
}

/**
 * Sends a secret's value straight from the masked prompt to the machine. A failure is only shown on
 * the page, never logged, since its cause could quote what was sent.
 */
function useSetSecret(entry: EnvironmentBot) {
  const m = useMessages();
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const enter = async (
    name: string,
    prompt: Omit<Parameters<typeof promptSecrets>[0], "message" | "fields"> &
      Omit<Parameters<typeof promptSecrets>[0]["fields"][number], "secure">,
  ): Promise<boolean> => {
    const { title, confirmText, label, placeholder } = prompt;
    const values = await promptSecrets({
      title,
      message: "",
      fields: [{ label, placeholder, secure: true }],
      confirmText,
    });
    const value = values?.[0];
    if (value === undefined || value === "") return false;
    setSaving(true);
    setFailure(null);
    const result = await runAtomCommand(
      appAtomRegistry,
      botSecretEnvironment.set,
      { environmentId: entry.environmentId, input: { botId: entry.bot.id, name, value } },
      { reportFailure: false },
    );
    setSaving(false);
    if (result._tag === "Failure") setFailure(environmentQueryError(result.cause, m));
    return result._tag === "Success";
  };
  return { saving, failure, setFailure, enter };
}

function AddSecretForm(props: { readonly entry: EnvironmentBot }) {
  const m = useMessages();
  const theme = useTheme();
  const input = useRef<TextInputRef>(null);
  const [name, setName] = useState("");
  const { saving, failure, enter } = useSetSecret(props.entry);
  const add = async () => {
    dismissKeyboard();
    const added = await enter(name, {
      title: name,
      label: m(msg("Secret value")),
      placeholder: m(msg("Value")),
      confirmText: m(msg({ context: "verb, adds a bot secret" })`Add`),
    });
    if (!added) return;
    input.current?.setText("");
    setName("");
  };
  return (
    <GroupedSection
      title={m(msg("Add a secret"))}
      footer={m(msg("Only its commands get these. The app never shows a saved value again."))}
    >
      <View layout={{ gap: rem(0.75), padding: rem(1) }}>
        <TextInput
          ref={input}
          placeholder={m(msg("NAME, like GITHUB_TOKEN"))}
          onBeforeTextChange={(edit) => (saving ? edit.text : edit.proposedText.toUpperCase())}
          onTextChanged={(change) => setName(change.text.toUpperCase())}
          layout={{ height: MIN_TOUCH_TARGET }}
          style={{ background: theme.screenClear }}
        />
        {failure === null ? null : <FailureText>{failure}</FailureText>}
        <View layout={{ flexDirection: "row", justifyContent: "flex-end" }}>
          <Button
            label={m(msg({ context: "verb, adds a bot secret" })`Add`)}
            tone="primary"
            compact
            loading={saving}
            disabled={name === ""}
            onPress={() => void add()}
          />
        </View>
      </View>
    </GroupedSection>
  );
}

function FailureText(props: { readonly children: string }) {
  const theme = useTheme();
  const size = useTextRoles();
  return (
    <Text fontSize={size("footnote")} color={theme.danger} numberOfLines={0}>
      {props.children}
    </Text>
  );
}

function SecretRow(props: {
  readonly entry: EnvironmentBot;
  readonly secret: BotSecretSummary;
  readonly canOperate: boolean;
}) {
  const { entry, secret } = props;
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const { monoFont } = useAppearanceTypography();
  const nowMs = useNowMinuteMs();
  const { saving, failure, setFailure, enter } = useSetSecret(entry);
  const secretName = secret.name;
  const replace = () => {
    const label = m(msg`New value for ${{ secretName }}`);
    return enter(secretName, {
      title: label,
      label,
      placeholder: m(msg("New value")),
      confirmText: m(msg("Save")),
    });
  };
  const remove = async () => {
    const confirmed = await confirm({
      title: m(msg`Delete ${{ secretName }}?`),
      message: m(msg("The bot's commands stop getting it.")),
      confirmText: m(msg({ context: "verb, confirm button" })`Delete`),
      destructive: true,
    });
    if (!confirmed) return;
    setFailure(null);
    const result = await runAtomCommand(appAtomRegistry, botSecretEnvironment.delete, {
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, name: secretName },
    });
    if (result._tag === "Failure") setFailure(environmentQueryError(result.cause, m));
  };
  return (
    <View
      layout={{
        gap: 8,
        paddingLeft: rem(1),
        paddingRight: rem(0.5),
        paddingTop: rem(0.75),
        paddingBottom: rem(0.75),
      }}
    >
      <View layout={{ flexDirection: "row", alignItems: "center", gap: 4 }}>
        <View layout={{ flex: 1, minWidth: 0, gap: 2 }}>
          <Text
            fontSize={size("body")}
            color={theme.foreground}
            numberOfLines={1}
            ellipsizeMode="tail"
            {...(monoFont === undefined ? {} : { font: monoFont })}
          >
            {secretName}
          </Text>
          <Text fontSize={size("caption")} color={theme.muted}>
            {formatRelativeTimeSentence(secret.updatedAt, updatedAgo, m, nowMs)}
          </Text>
        </View>
        {props.canOperate ? (
          <Button
            label={m(msg({ context: "verb, replaces a secret's value" })`Replace`)}
            tone="text"
            compact
            loading={saving}
            onPress={() => void replace()}
          />
        ) : null}
        {props.canOperate && !saving ? (
          <View layout={{ width: 44, height: 44, alignItems: "center", justifyContent: "center" }}>
            <Icon name="trash" size={18} color={theme.danger} />
            <MenuOverlay
              items={[]}
              onSelect={() => {}}
              onPress={() => void remove()}
              accessibilityTitle={m(msg`Delete ${{ secretName }}`)}
            />
          </View>
        ) : null}
      </View>
      {failure === null ? null : <FailureText>{failure}</FailureText>}
    </View>
  );
}
