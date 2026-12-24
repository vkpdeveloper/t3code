import { useAtomValue } from "@effect/atom-react";
import { useNavigation } from "@react-navigation/native";
import { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotListResult } from "@t3tools/contracts/bot";
import * as Option from "effect/Option";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { useGT } from "gt-react-native";
import type { ReactNode } from "react";
import { View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { AppBar } from "../../components/ui/AppBar";
import type { AppBarAction } from "../../components/ui/AppBar.types";
import { EmptyState } from "../../components/ui/EmptyState";
import { RefreshControl } from "../../components/ui/RefreshControl";
import { ScreenScrollView } from "../../components/ui/ScreenScrollView";
import type { EnvironmentBot } from "../../state/bots";
import { environmentPresentations } from "../../state/presentation";
import { serverEnvironment } from "../../state/server";
import { usePullToRefresh } from "../../state/use-pull-to-refresh";
import { useRetryEnvironment } from "../connection/useRetryEnvironment";
import { useEnvironmentLabel } from "./botPresence";
import { useRouteBot, type BotRouteParams } from "./botRoutes";

const NO_LIST_ATOM = Atom.make<AsyncResult.AsyncResult<BotListResult, unknown>>(
  AsyncResult.initial(),
);

/** Why the bot a route names is not there. A machine's bots are saved, so offline is the rare one. */
export function useMissingBotReason(environmentId: EnvironmentId) {
  const gt = useGT();
  const machine = useEnvironmentLabel(environmentId) ?? gt`This machine`;
  const phase = useAtomValue(environmentPresentations.connectionPhaseAtom(environmentId));
  const enabled = useAtomValue(serverEnvironment.botsEnabledAtom(environmentId));
  const listed = Option.isSome(
    AsyncResult.value(
      useAtomValue(
        enabled ? serverEnvironment.botsLive({ environmentId, input: {} }) : NO_LIST_ATOM,
      ),
    ),
  );
  // "reconnecting" lasts as long as the machine is away.
  if (phase === "connecting") {
    return { kind: "loading", title: gt`Connecting to ${{ machine }}` } as const;
  }
  if (phase !== "connected") {
    return { kind: "offline", title: gt`${{ machine }} is offline` } as const;
  }
  if (!enabled) {
    return {
      kind: "off",
      title: gt`Bots are turned off on ${{ machine }}`,
      detail: gt`Turn on Bots in its Labs settings`,
    } as const;
  }
  return listed
    ? ({ kind: "deleted", title: gt`This bot was deleted` } as const)
    : ({ kind: "loading", title: gt`Loading…` } as const);
}

function MissingBot(props: { readonly environmentId: EnvironmentId }) {
  const { environmentId } = props;
  const gt = useGT();
  const navigation = useNavigation();
  const retry = useRetryEnvironment();
  const reason = useMissingBotReason(environmentId);
  return (
    <EmptyState
      variant="plain"
      title={reason.title}
      detail={reason.kind === "off" ? reason.detail : undefined}
      {...(reason.kind === "offline"
        ? { actionLabel: gt`Try again`, onAction: () => void retry(environmentId) }
        : reason.kind === "deleted" && navigation.canGoBack()
          ? { actionLabel: gt`Back`, onAction: () => navigation.goBack() }
          : {})}
    />
  );
}

/** A page about one bot: its bar, then `children` for the bot the route names, or why it is gone. */
export function BotPage(props: {
  readonly params: BotRouteParams;
  readonly title: (entry: EnvironmentBot) => string;
  readonly actions?: (entry: EnvironmentBot) => ReadonlyArray<AppBarAction>;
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
        onBack={() => {
          if (navigation.canGoBack()) navigation.goBack();
        }}
      />
      {entry === null ? (
        <MissingBot environmentId={EnvironmentId.make(props.params.environmentId)} />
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
