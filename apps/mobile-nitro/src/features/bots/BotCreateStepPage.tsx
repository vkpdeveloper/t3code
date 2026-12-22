import { Children, isValidElement, type ReactNode, useEffect, useState } from "react";
import { List, ListDataSource, type ListRenderers, Text, View } from "nitro-ui-renderer";

import { KeyboardInset } from "../../ui/KeyboardInset.tsx";
import { useBottomInset } from "../../ui/bottomInsets.ts";
import { useSafeArea } from "../../ui/safeArea.ts";
import { useTheme } from "../../ui/theme.ts";
import { rem } from "../../ui/typography.ts";

const MAX_CONTENT_WIDTH = 720;
const CENTERED_LAYOUT = { width: "100%", maxWidth: MAX_CONTENT_WIDTH } as const;

type StepRows = { block: { readonly node: ReactNode } };

const renderers: ListRenderers<StepRows> = {
  block: ({ item }) => (
    <View layout={{ alignItems: "center", paddingBottom: rem(1.25) }}>
      <View layout={CENTERED_LAYOUT}>{item.data.node}</View>
    </View>
  ),
};

/**
 * One step of making a bot: its progress, a title, the content, and its actions pinned above the
 * keyboard. ScrollPage has its own keyboard inset and no room for actions, so this lists its blocks.
 */
export function BotCreateStepPage(props: {
  readonly index: number;
  readonly count: number;
  readonly title: string;
  readonly leading?: ReactNode;
  readonly children: ReactNode;
  readonly footer: ReactNode;
}) {
  const theme = useTheme();
  const insets = useSafeArea("top", "left", "right");
  const bottomInset = useBottomInset();
  const [rows] = useState(
    () =>
      new ListDataSource<StepRows>({
        isContentEqualByType: { block: (left, right) => left.data.node === right.data.node },
      }),
  );
  const heading = (
    <View key="heading" layout={{ flexDirection: "row", alignItems: "center", gap: 12 }}>
      {props.leading}
      <Text
        fontSize={24}
        fontWeight="bold"
        color={theme.foreground}
        numberOfLines={2}
        layout={{ flex: 1, minWidth: 0 }}
      >
        {props.title}
      </Text>
    </View>
  );
  // The native List owns its rows outside React, so each render hands it the current blocks.
  useEffect(() => {
    rows.replaceData(
      [heading, ...Children.toArray(props.children)].map((node, index) => ({
        type: "block",
        key: isValidElement(node) && node.key !== null ? String(node.key) : String(index),
        data: { node },
      })),
    );
  });
  const sides = { paddingLeft: insets.left + rem(1), paddingRight: insets.right + rem(1) };
  return (
    <KeyboardInset layout={{ flex: 1 }} style={{ background: theme.screen }}>
      <View layout={{ flex: 1, paddingTop: insets.top + rem(0.5) }}>
        <View layout={{ alignItems: "center", ...sides }}>
          <View layout={{ ...CENTERED_LAYOUT, flexDirection: "row", gap: 6 }}>
            {Array.from({ length: props.count }, (_, position) => (
              <View
                key={position}
                layout={{ flex: 1, height: 4 }}
                style={{
                  background: position <= props.index ? theme.primary : theme.border,
                  cornerRadius: 2,
                }}
              />
            ))}
          </View>
        </View>
        <List
          dataSource={rows}
          renderers={renderers}
          estimatedItemSize={120}
          contentPadding={{
            left: sides.paddingLeft,
            right: sides.paddingRight,
            top: rem(1.25),
            bottom: 4,
          }}
          layout={{ flex: 1, marginBottom: bottomInset }}
        />
      </View>
      <View
        layout={{
          position: "absolute",
          left: 0,
          right: 0,
          bottom: bottomInset,
          alignItems: "center",
          paddingTop: rem(0.75),
          paddingBottom: 8,
          ...sides,
        }}
        style={{ background: theme.screen }}
      >
        <View layout={{ ...CENTERED_LAYOUT, gap: 4 }}>{props.footer}</View>
      </View>
    </KeyboardInset>
  );
}
