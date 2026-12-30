import { useSyncExternalStore } from "react";

import { isPageInView, subscribePageInView } from "../lib/documentActivity";
import { useOwnerWindow } from "../lib/ownerWindow";

/** False while the tab or window is hidden, so live views can stop polling. */
export function useDocumentVisible(): boolean {
  const view = useOwnerWindow();
  return useSyncExternalStore(
    (listener) => subscribePageInView(listener, view),
    () => isPageInView(view),
  );
}
