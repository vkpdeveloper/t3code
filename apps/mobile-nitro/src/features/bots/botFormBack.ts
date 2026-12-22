import { useEffectEvent, useLayoutEffect } from "react";
import { Platform } from "nitro-ui-core";
import { StackActions, type StackNavigationProp, useNavigation } from "nitro-ui-navigation";

import { useIsFocused } from "../../lib/screenState.ts";
import type { DetailRoutes } from "../../routes.ts";

export interface LeaveAttempt {
  /** The user went back, rather than the app opening something else. */
  readonly wentBack: boolean;
  /** Leaves after all. It asks again, so the handler must let this one through. */
  readonly leave: () => void;
}

/**
 * While `active`, asks `keepsScreen` before this screen is removed: by the bar's back button, a
 * swipe, Android's Back, or the app opening something else. Returning true keeps the screen.
 */
export function useBotFormBack(
  active: boolean,
  keepsScreen: (attempt: LeaveAttempt) => boolean,
): void {
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const focused = useIsFocused();
  const onLeave = useEffectEvent(keepsScreen);
  useLayoutEffect(() => {
    if (!active) return;
    return navigation.addListener("beforeRemove", (event) => {
      const { action } = event.data;
      const kept = onLeave({
        // The native stack reports its back button and swipe as a pop.
        wentBack: action.type === "POP",
        leave: () => navigation.dispatch(action),
      });
      if (kept) event.preventDefault();
    });
  }, [active, navigation]);
  // With a handler set, Android's back gesture shows no preview of leaving, which may not happen.
  useLayoutEffect(() => {
    if (Platform.OS !== "android" || !active || !focused) return;
    navigation.setOptions({ onAndroidBackPress: () => navigation.dispatch(StackActions.pop()) });
    return () => navigation.setOptions({ onAndroidBackPress: undefined });
  }, [active, focused, navigation]);
}
