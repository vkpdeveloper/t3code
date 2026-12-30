import { useAtomRefresh, useAtomValue } from "@effect/atom-react";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import type { BotListResult } from "@t3tools/contracts/bot";
import * as Option from "effect/Option";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { type ReactNode, useState } from "react";
import { type StackNavigationProp, useNavigation } from "nitro-ui-navigation";
import { type RefreshControl, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { environmentPresentations } from "../../state/environments.ts";
import { serverEnvironment } from "../../state/server.ts";
import { type HeaderMenu, NavigationBar, type NavigationAction } from "../../ui/NavigationBar.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem } from "../../ui/typography.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { reconnectEnvironment } from "../settings/environmentActions.ts";
import { useMachineLabel } from "./botPresence.ts";
import { useRouteBot } from "./botRoutes.ts";

type AnyQuery = Atom.Atom<AsyncResult.AsyncResult<unknown, unknown>>;
const NO_LIST_ATOM = Atom.make<AsyncResult.AsyncResult<BotListResult, unknown>>(
  AsyncResult.initial(),
);
const NO_QUERY_ATOM: Atom.Atom<{ readonly waiting: boolean }> = Atom.make({ waiting: false });

/** Reads `query` again on a pull; the spinner stays until the read settles. */
export function useQueryRefresh(query: AnyQuery | null): RefreshControl | undefined {
  const [pulled, setPulled] = useState(false);
  const waiting = useAtomValue(query ?? NO_QUERY_ATOM, (result) => result.waiting);
  const refresh = useAtomRefresh(query ?? NO_QUERY_ATOM);
  const [wasWaiting, setWasWaiting] = useState(false);
  if (pulled && waiting && !wasWaiting) setWasWaiting(true);
  if (pulled && !waiting && wasWaiting) {
    setPulled(false);
    setWasWaiting(false);
  }
  if (query === null) return undefined;
  return {
    refreshing: pulled,
    onRefresh: () => {
      setPulled(true);
      refresh();
    },
  };
}

export interface BotPageActions {
  readonly items: ReadonlyArray<NavigationAction>;
  readonly onSelect: (id: string) => void;
}

/** A bot page's native bar over its scrolling body, on the screen color. */
export function BotScreen(props: {
  readonly title: string;
  readonly actions?: BotPageActions | undefined;
  readonly menu?: Omit<HeaderMenu, "id" | "icon"> | undefined;
  /** The query a pull on the page reads again. */
  readonly refreshQuery?: AnyQuery | null;
  /** Draws its own scrolling list, or an empty state, instead of the page's scroll view. */
  readonly scrolls?: boolean;
  /** For pages with text fields or a long list of blocks; see ScrollPage. */
  readonly lazy?: boolean;
  readonly children: ReactNode;
}) {
  const theme = useTheme();
  const bottomInset = useBottomInset();
  const refreshControl = useQueryRefresh(props.refreshQuery ?? null);
  return (
    <View layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <NavigationBar
        title={{ text: props.title }}
        {...(props.actions === undefined ? {} : { actions: props.actions })}
        {...(props.menu === undefined ? {} : { menu: props.menu })}
      />
      {props.scrolls === true ? (
        props.children
      ) : (
        <ScrollPage
          gap={rem(1.25)}
          paddingTop={rem(0.75)}
          paddingBottom={bottomInset + 32}
          paddingHorizontal={rem(1)}
          background={theme.screen}
          lazy={props.lazy === true}
          {...(refreshControl === undefined ? {} : { refreshControl })}
        >
          {props.children}
        </ScrollPage>
      )}
    </View>
  );
}

/** Why the bot a route names is not there. A machine's bots are saved, so offline is the rare one. */
function MissingBot(props: { readonly environmentId: EnvironmentId }) {
  const { environmentId } = props;
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const machine = useMachineLabel(environmentId) ?? m(msg("This machine"));
  const phase = useAtomValue(environmentPresentations.connectionPhaseAtom(environmentId));
  const enabled = useAtomValue(serverEnvironment.botsEnabledAtom(environmentId));
  const listed = useAtomValue(
    enabled ? serverEnvironment.botsLive({ environmentId, input: {} }) : NO_LIST_ATOM,
    (list) => Option.isSome(AsyncResult.value(list)),
  );
  // "reconnecting" lasts as long as the machine is away.
  if (phase === "connecting") {
    return <ListMessage icon="ellipsis" title={m(msg`Connecting to ${{ machine }}`)} />;
  }
  if (phase !== "connected") {
    return (
      <ListMessage
        icon="wifi.slash"
        title={m(msg`${{ machine }} is offline`)}
        onRetry={() => reconnectEnvironment(environmentId)}
      />
    );
  }
  if (!enabled) {
    return (
      <ListMessage
        icon="robot"
        title={m(msg`Bots are turned off on ${{ machine }}`)}
        detail={m(msg("Turn on Bots in its Labs settings"))}
      />
    );
  }
  if (!listed) return <ListMessage icon="ellipsis" title={m(msg("Loading…"))} />;
  return (
    <ListMessage
      icon="robot"
      title={m(msg("This bot was deleted"))}
      {...(navigation.canGoBack()
        ? { actionLabel: m(msg("Back")), onAction: () => navigation.goBack() }
        : {})}
    />
  );
}

/** A page about one bot: its bar, then `children` for the bot the route names, or why it is gone. */
export function BotPage(props: {
  readonly params: BotRouteParams;
  readonly title: (entry: EnvironmentBot) => string;
  readonly actions?: (entry: EnvironmentBot) => BotPageActions;
  readonly scrolls?: boolean;
  readonly lazy?: boolean;
  readonly refreshQuery?: (entry: EnvironmentBot) => AnyQuery;
  readonly children: (entry: EnvironmentBot) => ReactNode;
}) {
  const m = useMessages();
  const entry = useRouteBot(props.params);
  if (entry === null) {
    return (
      <BotScreen title={m(msg("Bot"))} scrolls>
        <MissingBot environmentId={props.params.environmentId} />
      </BotScreen>
    );
  }
  return (
    <BotScreen
      title={props.title(entry)}
      actions={props.actions?.(entry)}
      refreshQuery={props.refreshQuery?.(entry) ?? null}
      scrolls={props.scrolls === true}
      lazy={props.lazy === true}
    >
      {props.children(entry)}
    </BotScreen>
  );
}
