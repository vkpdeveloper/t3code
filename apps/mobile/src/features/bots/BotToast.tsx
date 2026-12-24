import { useAtomValue } from "@effect/atom-react";
import * as Atom from "effect/reactivity/Atom";
import { useGT } from "gt-react-native";
import { useState } from "react";
import { View } from "react-native";
import { useKeyboardState } from "react-native-keyboard-controller";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { Toast } from "../../components/ui/Toast";
import { useDeadlinePassed } from "../../lib/clock";
import { appAtomRegistry } from "../../state/atom-registry";

const TOAST_MS = 5_000;
// Clears a chat's composer and a page's floating button.
const BOTTOM_GAP = 88;

interface BotToast {
  readonly message: string;
  readonly undo?: () => void;
}

const botToastAtom = Atom.make<BotToast | null>(null).pipe(
  Atom.keepAlive,
  Atom.withLabel("mobile-bot-toast"),
);

/** Says what a bot control just did, with Undo where it can be taken back. */
export function showBotToast(toast: BotToast): void {
  appAtomRegistry.set(botToastAtom, toast);
}

export function BotToastHost() {
  const toast = useAtomValue(botToastAtom);
  return toast === null ? null : <BotToastCard toast={toast} />;
}

function BotToastCard(props: { readonly toast: BotToast }) {
  const gt = useGT();
  const { toast } = props;
  const insets = useSafeAreaInsets();
  const keyboard = useKeyboardState((state) => (state.isVisible ? state.height : 0));
  const read = () => ({ toast, until: Date.now() + TOAST_MS });
  const [shown, setShown] = useState(read);
  if (shown.toast !== toast) setShown(read);
  const expired = useDeadlinePassed(shown.until);
  const close = () => {
    if (appAtomRegistry.get(botToastAtom) === toast) appAtomRegistry.set(botToastAtom, null);
  };
  if (expired) return null;
  const { undo } = toast;
  return (
    <View
      pointerEvents="box-none"
      className="absolute inset-x-0 items-center px-4"
      style={{ bottom: Math.max(insets.bottom, keyboard) + BOTTOM_GAP }}
    >
      <View pointerEvents="box-none" className="w-full max-w-md">
        <Toast
          message={toast.message}
          dismissMode="swipe"
          onDismiss={close}
          {...(undo === undefined
            ? {}
            : {
                action: {
                  label: gt`Undo`,
                  onPress: () => {
                    close();
                    undo();
                  },
                },
              })}
        />
      </View>
    </View>
  );
}
