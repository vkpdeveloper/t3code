import { useAtomRefresh, useAtomValue } from "@effect/atom-react";
import { errorDisplayMessage } from "@t3tools/client-runtime/errors";
import * as Cause from "effect/Cause";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";

import { type MessageResolver, useMessages } from "../i18n/messages.ts";

const EMPTY_QUERY_ATOM = Atom.make(AsyncResult.initial<never, never>(false)).pipe(
  Atom.withLabel("nitro:environment-query:none"),
);

/** apps/mobile's EnvironmentQueryView: a query's data, why it failed, and a way to ask again. */
export interface EnvironmentQueryView<A> {
  readonly data: A | null;
  readonly error: string | null;
  readonly isPending: boolean;
  readonly refresh: () => void;
}

export function environmentQueryError(cause: Cause.Cause<unknown>, m: MessageResolver): string {
  // A request cut off by a dropped connection carries no error of its own.
  if (Cause.hasInterruptsOnly(cause)) return m(msg("The connection dropped before this finished."));
  return errorDisplayMessage(Cause.squash(cause), m) ?? m(msg("The environment request failed."));
}

export function useEnvironmentQuery<A, E>(
  atom: Atom.Atom<AsyncResult.AsyncResult<A, E>> | null,
): EnvironmentQueryView<A> {
  const selected = atom ?? EMPTY_QUERY_ATOM;
  const result = useAtomValue(selected);
  const refresh = useAtomRefresh(selected);
  const m = useMessages();
  return {
    data: AsyncResult.getOrElse(result, () => null),
    error: result._tag === "Failure" ? environmentQueryError(result.cause, m) : null,
    isPending: atom !== null && result.waiting,
    refresh,
  };
}
