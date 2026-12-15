import { useGT } from "gt-react-native";
import { View } from "react-native";

import { AppActivityIndicator } from "../../components/ui/AppActivityIndicator";
import { AppText as Text } from "../../components/ui/AppText";
import { Button } from "../../components/ui/Button";
import type { EnvironmentQueryView } from "../../state/query";

/** A bot page's list until it arrives: a loading line, or why it failed and a way to ask again. */
export function BotLoadState(props: { readonly query: EnvironmentQueryView<unknown> }) {
  const gt = useGT();
  const { query } = props;
  if (query.error !== null) {
    return (
      <View className="flex-row items-center gap-3 px-1">
        <Text selectable className="min-w-0 flex-1 text-sm text-danger-foreground">
          {query.error}
        </Text>
        <Button
          label={gt`Try again`}
          size="compact"
          loading={query.isPending}
          onPress={query.refresh}
        />
      </View>
    );
  }
  if (query.data !== null) return null;
  return (
    <View className="flex-row items-center gap-2 px-1 py-2">
      <AppActivityIndicator />
      <Text className="text-sm text-foreground-muted">{gt`Loading…`}</Text>
    </View>
  );
}
