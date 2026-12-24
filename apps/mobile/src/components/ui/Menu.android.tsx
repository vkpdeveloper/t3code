import * as Haptics from "../../lib/haptics";
import { cloneElement, isValidElement, type ReactElement } from "react";
import { type PressableProps, Pressable } from "react-native";
import { isHeldPress } from "../../lib/heldPress";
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
    const child = props.children as ReactElement<
      Pick<PressableProps, "android_disableSound" | "onLongPress" | "onPress">
    >;
    return (
      <AndroidAnchoredMenu
        actions={props.actions}
        className={props.className}
        title={props.title}
        style={props.style}
        onPressAction={props.onPressAction}
      >
        {(open) => {
          const { onPress } = child.props;
          const openFromHold = () => {
            void Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Medium);
            open();
          };
          return cloneElement(child, {
            // A child without a press of its own stays silent when tapped.
            android_disableSound: onPress ? child.props.android_disableSound : true,
            onLongPress: openFromHold,
            onPress: (event) => {
              if (isHeldPress(event)) openFromHold();
              else onPress?.(event);
            },
          });
        }}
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
