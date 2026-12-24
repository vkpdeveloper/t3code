import { showToast } from "../../ui/uikit.ts";

const UNDO_MS = 5_000;
let hideLast = () => {};

/** Says for five seconds what changed, with a way back. Returns what hides it sooner. */
export function showUndoToast(message: string, actionTitle: string, onUndo: () => void) {
  hideLast();
  const dismiss = showToast({ message, actionTitle, onAction: onUndo, onDismiss: () => {} });
  const timer = setTimeout(dismiss, UNDO_MS);
  hideLast = () => {
    clearTimeout(timer);
    dismiss();
  };
  return hideLast;
}
