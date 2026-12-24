import { useAtomRefresh, useAtomValue } from "@effect/atom-react";
import type * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { type ReactNode, useState } from "react";
import { type RefreshControl, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { type HeaderMenu, NavigationBar, type NavigationAction } from "../../ui/NavigationBar.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem } from "../../ui/typography.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { useRouteBot } from "./botRoutes.ts";

type AnyQuery = Atom.Atom<AsyncResult.AsyncResult<unknown, unknown>>;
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

/**
 * A page about one bot: its bar, then `children` for the bot the route names. A bot deleted
 * while its page is open, or one whose machine stops listing it, leaves a plain notice.
 */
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
        <ListMessage
          icon="robot"
          title={m(msg("This bot is gone"))}
          detail={m(msg("It was deleted, or its machine is not connected."))}
        />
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
