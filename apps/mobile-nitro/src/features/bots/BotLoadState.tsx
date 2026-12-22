import { msg } from "gt-i18n";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { EnvironmentQueryView } from "../../state/query.ts";
import { ActivityIndicator } from "../../ui/ActivityIndicator.tsx";
import { Button } from "../../ui/Button.tsx";
import { useTheme } from "../../ui/theme.ts";
import { useTextRoles } from "../../ui/typography.ts";

/** A bot page's list until it arrives: a loading line, or why it failed and a way to ask again. */
export function BotLoadState(props: { readonly query: EnvironmentQueryView<unknown> }) {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const { query } = props;
  if (query.error !== null) {
    return (
      <View layout={{ flexDirection: "row", alignItems: "center", gap: 12, paddingLeft: 4 }}>
        <Text
          fontSize={size("footnote")}
          color={theme.danger}
          numberOfLines={0}
          layout={{ flex: 1, minWidth: 0 }}
        >
          {query.error}
        </Text>
        <Button
          label={m(msg("Try again"))}
          compact
          loading={query.isPending}
          onPress={query.refresh}
        />
      </View>
    );
  }
  if (query.data !== null) return null;
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        gap: 8,
        paddingLeft: 4,
        paddingTop: 8,
        paddingBottom: 8,
      }}
    >
      <ActivityIndicator />
      <Text fontSize={size("footnote")} color={theme.muted}>
        {m(msg("Loading…"))}
      </Text>
    </View>
  );
}
