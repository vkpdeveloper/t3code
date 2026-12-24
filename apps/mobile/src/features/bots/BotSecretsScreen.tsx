import { useAtomValue } from "@effect/atom-react";
import type { StaticScreenProps } from "@react-navigation/native";
import { updatedAgo } from "@t3tools/client-runtime/relative-time";
import type { BotSecretSummary } from "@t3tools/contracts/botSecrets";
import { useGT, useMessages } from "gt-react-native";
import { useState } from "react";
import { View } from "react-native";

import { RelativeTime } from "../../components/RelativeTime";
import { AppText as Text, AppTextInput as TextInput } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import * as Dialog from "../../components/ui/Dialog";
import { IconButton } from "../../components/ui/IconButton";
import { ListSection } from "../../components/ui/ListSection";
import { SecretTextInput } from "../../components/ui/SecretTextInput";
import { cn } from "../../lib/cn";
import { botSecretEnvironment } from "../../state/botSecrets";
import type { EnvironmentBot } from "../../state/bots";
import { formatEnvironmentQueryError, useEnvironmentQuery } from "../../state/query";
import { useAtomCommand } from "../../state/use-atom-command";
import { BotLoadState } from "./BotLoadState";
import { BotPage } from "./BotPage";
import type { BotRouteParams } from "./botRoutes";

export function BotSecretsScreen(props: StaticScreenProps<BotRouteParams>) {
  const gt = useGT();
  return (
    <BotPage params={props.route.params} title={() => gt`Secrets`}>
      {(entry) => <BotSecretsBody entry={entry} />}
    </BotPage>
  );
}

/** A bot's secrets by name. Values go in and never come back out. */
function BotSecretsBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { entry } = props;
  const secrets = useEnvironmentQuery(
    botSecretEnvironment.list({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id },
    }),
  );
  const canOperate = useAtomValue(botSecretEnvironment.set.permissionAtom(entry.environmentId));
  const list = secrets.data?.secrets ?? [];
  return (
    <>
      {secrets.error !== null || secrets.data === null ? <BotLoadState query={secrets} /> : null}
      {list.length > 0 ? (
        <ListSection>
          {list.map((secret, index) => (
            <SecretRow
              key={secret.name}
              entry={entry}
              secret={secret}
              first={index === 0}
              canOperate={canOperate}
            />
          ))}
        </ListSection>
      ) : null}
      {canOperate ? (
        <AddSecretForm entry={entry} />
      ) : secrets.data !== null && list.length === 0 ? (
        <Text className="px-1 text-sm text-foreground-muted">{gt`No secrets yet.`}</Text>
      ) : null}
    </>
  );
}

function AddSecretForm(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const m = useMessages();
  const { entry } = props;
  const setSecret = useAtomCommand(botSecretEnvironment.set, "bot secret add");
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const add = async (submitted: string) => {
    if (name === "" || submitted === "") return;
    setSaving(true);
    setFailure(null);
    const result = await setSecret({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, name, value: submitted },
    });
    setSaving(false);
    if (result._tag === "Success") {
      setName("");
      setValue("");
    } else {
      setFailure(formatEnvironmentQueryError(result.cause, m));
    }
  };
  return (
    <ListSection
      title={gt`Add a secret`}
      footer={gt`Only its commands get these. The app never shows a saved value again.`}
    >
      <View className="gap-3 p-4">
        <TextInput
          accessibilityLabel={gt`Secret name`}
          placeholder={gt`NAME, like GITHUB_TOKEN`}
          value={name}
          onChangeText={(text) => setName(text.toUpperCase())}
          editable={!saving}
          autoCapitalize="characters"
          autoCorrect={false}
          autoComplete="off"
          spellCheck={false}
          className="font-mono text-base text-foreground"
        />
        <SecretTextInput
          accessibilityLabel={gt`Secret value`}
          placeholder={gt`Value`}
          value={value}
          onChangeText={setValue}
          onSubmitEditing={(submitted) => void add(submitted)}
          editable={!saving}
        />
        {failure === null ? null : (
          <Text selectable className="text-sm text-danger-foreground">
            {failure}
          </Text>
        )}
        <View className="flex-row justify-end">
          <Button
            label={gt({ context: "verb, adds a bot secret" })`Add`}
            tone="primary"
            size="compact"
            loading={saving}
            disabled={saving || name === "" || value === ""}
            onPress={() => void add(value)}
          />
        </View>
      </View>
    </ListSection>
  );
}

function SecretRow(props: {
  readonly entry: EnvironmentBot;
  readonly secret: BotSecretSummary;
  readonly first: boolean;
  readonly canOperate: boolean;
}) {
  const gt = useGT();
  const m = useMessages();
  const { entry, secret } = props;
  const setSecret = useAtomCommand(botSecretEnvironment.set, "bot secret replace");
  const deleteSecret = useAtomCommand(botSecretEnvironment.delete, "bot secret delete");
  const [replacing, setReplacing] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const secretName = secret.name;
  const replace = async (value: string) => {
    if (value === "") return;
    setSaving(true);
    setFailure(null);
    const result = await setSecret({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, name: secret.name, value },
    });
    setSaving(false);
    if (result._tag === "Success") setReplacing(null);
    else setFailure(formatEnvironmentQueryError(result.cause, m));
  };
  const confirmDelete = () =>
    Dialog.confirm({
      title: gt`Delete ${{ secretName }}?`,
      message: gt`The bot's commands stop getting it.`,
      confirmText: gt({ context: "verb, confirm button" })`Delete`,
      destructive: true,
      onConfirm: () => {
        setFailure(null);
        void deleteSecret({
          environmentId: entry.environmentId,
          input: { botId: entry.bot.id, name: secret.name },
        }).then((result) => {
          if (result._tag === "Failure") setFailure(formatEnvironmentQueryError(result.cause, m));
        });
      },
    });
  return (
    <View className={cn("gap-2 px-4 py-3", !props.first && "border-t border-border-subtle")}>
      <View className="flex-row items-center gap-2">
        <View className="min-w-0 flex-1 gap-0.5">
          <Text className="font-mono text-base text-foreground" numberOfLines={1}>
            {secret.name}
          </Text>
          <Text className="text-xs text-foreground-muted">
            <RelativeTime timestamp={secret.updatedAt} sentence={updatedAgo} />
          </Text>
        </View>
        {props.canOperate && replacing === null ? (
          <>
            <Button
              label={gt({ context: "verb, replaces a secret's value" })`Replace`}
              accessibilityLabel={gt`Replace ${{ secretName }}`}
              tone="text"
              size="compact"
              onPress={() => setReplacing("")}
            />
            <IconButton
              accessibilityLabel={gt`Delete ${{ secretName }}`}
              icon="trash"
              variant="danger"
              onPress={confirmDelete}
            />
          </>
        ) : null}
      </View>
      {replacing === null ? null : (
        <>
          <SecretTextInput
            accessibilityLabel={gt`New value for ${{ secretName }}`}
            placeholder={gt`New value`}
            value={replacing}
            onChangeText={setReplacing}
            onSubmitEditing={(value) => void replace(value)}
            editable={!saving}
          />
          <View className="flex-row justify-end gap-2">
            <Button
              label={gt`Cancel`}
              tone="text"
              size="compact"
              disabled={saving}
              onPress={() => {
                setReplacing(null);
                setFailure(null);
              }}
            />
            <Button
              label={gt`Save`}
              tone="primary"
              size="compact"
              loading={saving}
              disabled={saving || replacing === ""}
              onPress={() => void replace(replacing)}
            />
          </View>
        </>
      )}
      {failure === null ? null : (
        <Text selectable className="text-sm text-danger-foreground">
          {failure}
        </Text>
      )}
    </View>
  );
}
