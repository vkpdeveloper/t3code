import type { ReactNode } from "react";
import { Platform } from "nitro-ui-core";
import { isLiquidGlassSupported, LiquidGlassView } from "nitro-ui-glass";
import { View, type ViewProps } from "nitro-ui-renderer";

import { useTheme } from "./theme.ts";

const glassSupported = Platform.OS === "ios" && isLiquidGlassSupported;

/**
 * apps/mobile's floating glass: Liquid Glass on iOS 26+, else the theme's glass fallback with a rim.
 * `interactive` gives tappable glass UIKit's press response.
 */
export function GlassSurface(props: {
  readonly cornerRadius: number;
  readonly interactive?: boolean;
  /** For a card over a page with text: the fallback has no blur, so its tint must hide the page. */
  readonly solid?: boolean;
  readonly layout?: ViewProps["layout"];
  readonly children?: ReactNode;
}) {
  const theme = useTheme();
  if (glassSupported) {
    return (
      <LiquidGlassView
        interactive={props.interactive ?? false}
        style={{ cornerRadius: props.cornerRadius }}
        layout={props.layout}
      >
        {props.children}
      </LiquidGlassView>
    );
  }
  return (
    <View
      layout={{ ...props.layout, borderWidth: 1 }}
      style={{
        background: props.solid === true ? theme.groupedCard : theme.glassFallback,
        borderColor: theme.border,
        cornerRadius: props.cornerRadius,
      }}
    >
      {props.children}
    </View>
  );
}
