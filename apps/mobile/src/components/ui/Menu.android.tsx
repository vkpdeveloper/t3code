import * as Haptics from "../../lib/haptics";
import { cloneElement, isValidElement, type ReactElement } from "react";
import { Pressable, type PressableProps } from "react-native";
import { AndroidAnchoredMenu } from "./AndroidAnchoredMenu.android";
import { ControlPill } from "./ControlPill";
import type { MenuProps } from "./Menu.types";

// A trigger that draws its own Android press feedback keeps the touch so the ripple plays; any
// other trigger sits under one Pressable that opens the menu.
function ownsPressFeedback(
  node: MenuProps["children"],
): node is ReactElement<Pick<PressableProps, "onPress" | "android_ripple">> {
  if (!isValidElement<Pick<PressableProps, "android_ripple">>(node)) return false;
  return (
    node.type === ControlPill ||
    (node.type === Pressable && node.props.android_ripple !== undefined)
  );
}

export function Menu(props: MenuProps) {
  if (props.shouldOpenOnLongPress && isValidElement(props.children)) {
    const child = props.children as ReactElement<{ onLongPress?: () => void }>;
    return (
      <AndroidAnchoredMenu
        actions={props.actions}
        className={props.className}
        title={props.title}
        style={props.style}
        onPressAction={props.onPressAction}
      >
        {(open) =>
          cloneElement(child, {
            onLongPress: () => {
              void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
              open();
            },
          })
        }
      </AndroidAnchoredMenu>
    );
  }
  if (ownsPressFeedback(props.children)) {
    const child = props.children;
    return (
      <AndroidAnchoredMenu
        actions={props.actions}
        className={props.className}
        title={props.title}
        style={props.style}
        onPressAction={props.onPressAction}
      >
        {(open) => cloneElement(child, { onPress: open })}
      </AndroidAnchoredMenu>
    );
  }
  return (
    <AndroidAnchoredMenu
      actions={props.actions}
      accessibilityLabel={props.accessibilityLabel}
      className={props.className}
      title={props.title}
      style={props.style}
      onPressAction={props.onPressAction}
    >
      {props.children}
    </AndroidAnchoredMenu>
  );
}
