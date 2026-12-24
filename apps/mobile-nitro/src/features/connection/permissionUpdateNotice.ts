import { sessionHasLegacyPermissions } from "@t3tools/contracts/auth";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";

import { m } from "../../i18n/messages.ts";
import { t3Platform } from "../../platform/native.ts";
import { environmentPresentations } from "../../state/environments.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { environmentSession } from "../../state/server.ts";
import { showAlert } from "../../ui/uikit.ts";

const storageKey = "t3code.permission-update.v1";

const legacyPermissionEnvironmentsAtom = Atom.make((get) =>
  [...get(environmentPresentations.presentationsAtom).entries()].flatMap(
    ([environmentId, presentation]) => {
      const session = get(environmentSession.sessionStateAtom(environmentId));
      return session._tag === "Success" &&
        !session.waiting &&
        sessionHasLegacyPermissions(session.value)
        ? [{ environmentId, label: presentation.entry.target.label }]
        : [];
    },
  ),
).pipe(Atom.withLabel("nitro:legacy-permission-environments"));

function loadDismissedEnvironmentIds(): Set<string> {
  try {
    const raw = t3Platform().getSecureItem(storageKey);
    const value: unknown = raw === undefined ? [] : JSON.parse(raw);
    return new Set(
      Array.isArray(value) ? value.filter((id): id is string => typeof id === "string") : [],
    );
  } catch {
    return new Set();
  }
}

/**
 * apps/mobile's installPermissionUpdateNotice: tells the user, once per environment, that a
 * paired session still carries the legacy permission set. One alert at a time.
 */
export function installPermissionUpdateNotice(): () => void {
  const dismissed = loadDismissedEnvironmentIds();
  const shownThisLaunch = new Set<string>();
  let showing = false;
  let disposed = false;

  const presentNext = () => {
    if (disposed || showing) return;
    const environment = appAtomRegistry
      .get(legacyPermissionEnvironmentsAtom)
      .find(
        ({ environmentId }) => !dismissed.has(environmentId) && !shownThisLaunch.has(environmentId),
      );
    if (!environment) return;
    showing = true;
    shownThisLaunch.add(environment.environmentId);
    void showAlert(
      m(msg`Permissions have changed for ${{ environment: environment.label }}`),
      m(
        msg(
          "This connection still uses the old permissions, so some actions may no longer be available. Pair again using a new link with the permissions you need.",
        ),
      ),
      [{ title: m(msg("Got it")) }],
    ).then(() => {
      dismissed.add(environment.environmentId);
      showing = false;
      try {
        t3Platform().setSecureItem(storageKey, JSON.stringify([...dismissed]));
      } catch {}
      presentNext();
    });
  };

  const unsubscribe = appAtomRegistry.subscribe(legacyPermissionEnvironmentsAtom, presentNext, {
    immediate: true,
  });
  return () => {
    disposed = true;
    unsubscribe();
  };
}
