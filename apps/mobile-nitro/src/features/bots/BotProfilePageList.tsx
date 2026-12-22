import type { ReactNode } from "react";
import { Platform } from "nitro-ui-core";
import { View } from "nitro-ui-renderer";

import { useBottomInset } from "../../ui/bottomInsets.ts";
import { ScrollPage } from "../../ui/ScrollPage.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem } from "../../ui/typography.ts";
import { useQueryRefresh } from "./BotPage.tsx";

/**
 * The scrolling body of a page that lists what a bot keeps; a pull reads `query` again. Each child
 * gets its own cell, so pass the blocks themselves and not one component that draws them all.
 */
export function BotProfilePageList(props: {
  readonly query: Parameters<typeof useQueryRefresh>[0];
  readonly gap: number;
  readonly children: ReactNode;
}) {
  const theme = useTheme();
  const bottomInset = useBottomInset();
  const refreshControl = useQueryRefresh(props.query);
  return (
    <ScrollPage
      lazy
      gap={props.gap}
      paddingTop={rem(0.75)}
      paddingBottom={bottomInset + 32}
      paddingHorizontal={rem(1)}
      background={theme.screen}
      {...(refreshControl === undefined ? {} : { refreshControl })}
    >
      {props.children}
    </ScrollPage>
  );
}

export const CARD_ROW_LAYOUT = {
  gap: 4,
  paddingLeft: rem(1),
  paddingRight: rem(1),
  paddingTop: rem(0.75),
  paddingBottom: rem(0.75),
} as const;

/** One row of a grouped card whose rows are cells of their own, cut at the card's rounded ends. */
export function CardRow(props: {
  readonly first: boolean;
  readonly last: boolean;
  readonly children: ReactNode;
}) {
  const theme = useTheme();
  const radius = Platform.OS === "android" ? 28 : 24;
  return (
    <View
      layout={{ overflow: "hidden" }}
      style={{
        background: theme.groupedCard,
        cornerRadius: props.first || props.last ? radius : 0,
        maskedCorners: [
          ...(props.first ? (["topLeft", "topRight"] as const) : []),
          ...(props.last ? (["bottomLeft", "bottomRight"] as const) : []),
        ],
      }}
    >
      {props.children}
    </View>
  );
}
