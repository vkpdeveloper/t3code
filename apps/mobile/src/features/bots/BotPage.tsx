import { useNavigation } from "@react-navigation/native";
import type * as AsyncResult from "effect/reactivity/AsyncResult";
import type * as Atom from "effect/reactivity/Atom";
import { useGT } from "gt-react-native";
import type { ReactNode } from "react";
import { View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { AppBar } from "../../components/ui/AppBar";
import type { AppBarAction, AppBarConfirm } from "../../components/ui/AppBar.types";
import { EmptyState } from "../../components/ui/EmptyState";
import { RefreshControl } from "../../components/ui/RefreshControl";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import type { EnvironmentBot } from "../../state/bots";
import { usePullToRefresh } from "../../state/use-pull-to-refresh";
import { useRouteBot, type BotRouteParams } from "./botRoutes";

/**
 * A page about one bot: its bar, then `children` for the bot the route names. A bot deleted
 * while its page is open, or one whose machine stops listing it, leaves a plain notice.
 */
export function BotPage(props: {
  readonly params: BotRouteParams;
  readonly title: (entry: EnvironmentBot) => string;
  readonly actions?: (entry: EnvironmentBot) => ReadonlyArray<AppBarAction>;
  readonly confirm?: AppBarConfirm;
  /** Draws its own scrolling list instead of the page's scroll view. */
  readonly scrolls?: boolean;
  /** The query a pull on the page's scroll view reads again. */
  readonly refreshQuery?: (
    entry: EnvironmentBot,
  ) => Atom.Atom<AsyncResult.AsyncResult<unknown, unknown>>;
  readonly children: (entry: EnvironmentBot) => ReactNode;
}) {
  const gt = useGT();
  const navigation = useNavigation();
  const insets = useSafeAreaInsets();
  const entry = useRouteBot(props.params);
  const pull = usePullToRefresh(entry === null ? null : (props.refreshQuery?.(entry) ?? null));
  return (
    <View className="flex-1 bg-screen">
      <AppBar
        title={entry === null ? gt`Bot` : props.title(entry)}
        {...(entry === null || props.actions === undefined
          ? {}
          : { actions: props.actions(entry) })}
        {...(entry === null || props.confirm === undefined ? {} : { confirm: props.confirm })}
        onBack={() => {
          if (navigation.canGoBack()) navigation.goBack();
        }}
      />
      {entry === null ? (
        <EmptyState
          variant="plain"
          title={gt`This bot is gone`}
          detail={gt`It was deleted, or its machine is not connected.`}
        />
      ) : props.scrolls === true ? (
        props.children(entry)
      ) : (
        <ScreenScrollView
          contentInsetAdjustmentBehavior="automatic"
          keyboardShouldPersistTaps="handled"
          keyboardDismissMode="on-drag"
          contentContainerClassName="gap-5 px-4 pt-3"
          contentContainerStyle={{ paddingBottom: insets.bottom + 32 }}
          refreshControl={
            props.refreshQuery === undefined ? undefined : (
              <RefreshControl
                refreshing={pull.refreshing}
                onRefresh={() => void pull.onRefresh()}
              />
            )
          }
        >
          {props.children(entry)}
        </ScreenScrollView>
      )}
    </View>
  );
}
