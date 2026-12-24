import { useAtomValue } from "@effect/atom-react";
import {
  connectionCatalogDisplayUrl,
  pullRequestRoutingConnectionKey,
  pullRequestRoutingPermissionFor,
  type PullRequestRoutingPermission,
} from "@t3tools/client-runtime/connection";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { type Msg, msg } from "gt-i18n";
import { useState } from "react";
import { Text, View } from "nitro-ui-renderer";

import { m as mNow, useMessages } from "../../i18n/messages.ts";
import { environmentCatalog } from "../../state/environments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { alert } from "../../ui/uikit.ts";
import { ChoiceRow, Note } from "../settings/controls.tsx";

const options: ReadonlyArray<{
  readonly value: PullRequestRoutingPermission;
  readonly label: string | Msg;
  readonly description: string;
}> = [
  {
    value: "off",
    label: msg({ context: "pull request routing permission" })`Off`,
    description: msg("Keep source control requests on this environment."),
  },
  {
    value: "read",
    label: msg("Read PRs"),
    description: msg("Share PR data with other enabled environments."),
  },
  {
    value: "read-write",
    label: msg("Read and act"),
    description: msg(
      "Actions may use broader source control permissions than the original environment.",
    ),
  },
];

/** apps/mobile's PullRequestRoutingSettings: per environment, whether it shares PR data and access. */
export function PullRequestRoutingSettings() {
  const theme = useTheme();
  const m = useMessages();
  const catalog = useAtomValue(environmentCatalog.catalogValueAtom);
  const permissions = useAtomValue(environmentCatalog.pullRequestRoutingPermissionsValueAtom);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  if (catalog.entries.size === 0) return null;

  const save = async (environmentId: EnvironmentId, permission: PullRequestRoutingPermission) => {
    setSaving(true);
    const result = await runAtomCommand(
      appAtomRegistry,
      environmentCatalog.setPullRequestRoutingPermission,
      { environmentId, permission },
    );
    setSaving(false);
    if (result._tag === "Failure") {
      alert(
        mNow(msg("Could not save pull request routing permission")),
        mNow(msg("Try again before leaving this screen.")),
      );
    }
  };

  return (
    <View layout={{ gap: 12, paddingTop: 20 }}>
      <GroupedSection title={m(msg("Pull request routing"))}>
        {[...catalog.entries.values()].map((entry) => {
          const environmentId = entry.target.environmentId;
          const selected = pullRequestRoutingPermissionFor(entry, permissions);
          const disabled =
            !catalog.isReady || saving || pullRequestRoutingConnectionKey(entry) === null;
          const open = expanded === environmentId;
          return (
            <View key={environmentId}>
              <Pressable
                onPress={() => setExpanded(open ? null : environmentId)}
                layout={{
                  flexDirection: "row",
                  alignItems: "center",
                  gap: 12,
                  paddingLeft: 18,
                  paddingRight: 18,
                  paddingTop: 14,
                  paddingBottom: 14,
                }}
              >
                <View layout={{ flex: 1, gap: 2 }}>
                  <Text fontSize={16} fontWeight="bold" color={theme.foreground} numberOfLines={1}>
                    {entry.target.label}
                  </Text>
                  <Text fontSize={12} color={theme.secondary} numberOfLines={1}>
                    {connectionCatalogDisplayUrl(entry) ?? "T3 Connect"}
                  </Text>
                </View>
                <Text fontSize={14} color={theme.secondary}>
                  {m(options.find((option) => option.value === selected)?.label ?? "")}
                </Text>
                <Icon
                  name={open ? "chevron.up" : "chevron.down"}
                  size={12}
                  color={theme.iconMuted}
                />
              </Pressable>
              {open
                ? options.map((option) => (
                    <ChoiceRow
                      key={option.value}
                      title={m(option.label)}
                      description={m(option.description)}
                      selected={selected === option.value}
                      disabled={disabled}
                      onPress={() => void save(environmentId, option.value)}
                    />
                  ))
                : null}
            </View>
          );
        })}
      </GroupedSection>
      <Note>
        {m(
          msg(
            "Choose environments you trust to share PR data and use each other's source control access. Enable both environments. This applies only to this client.",
          ),
        )}
      </Note>
    </View>
  );
}
