import { RegistryContext, useAtomValue } from "@effect/atom-react";
import { offersLinkedEnvironments } from "@t3tools/client-runtime/link-request";
import { peerLinkHealth } from "@t3tools/client-runtime/state/peerLinks";
import { AuthAccessReadScope } from "@t3tools/contracts/auth";
import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import * as AsyncResult from "effect/reactivity/AsyncResult";
import * as DateTime from "effect/DateTime";
import { msg, part, plural } from "gt-i18n";
import { useContext, useEffect, useState } from "react";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { useIsFocused } from "../../lib/screenState.ts";
import { onAppStateChange } from "../../platform/deviceSignals.ts";
import { peerLinkEnvironment } from "../../state/peerLinks.ts";
import { useEnvironmentScope } from "../../state/server.ts";
import { environmentServerConfigsAtom } from "../../state/threadList.ts";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { useTheme } from "../../ui/theme.ts";

/** apps/mobile's LinkedEnvironmentsSection: the machines `environmentId` links to, with health. */
export function LinkedEnvironmentsSection(props: {
  readonly environmentId: EnvironmentId;
  readonly environmentLabel: string;
}) {
  const canRead = useEnvironmentScope(props.environmentId, AuthAccessReadScope);
  const offers = useAtomValue(environmentServerConfigsAtom, (configs) =>
    offersLinkedEnvironments(configs.get(props.environmentId)),
  );
  return canRead && offers ? <LinkedEnvironmentsList {...props} /> : null;
}

function LinkedEnvironmentsList(props: {
  readonly environmentId: EnvironmentId;
  readonly environmentLabel: string;
}) {
  const theme = useTheme();
  const m = useMessages();
  const registry = useContext(RegistryContext);
  const focused = useIsFocused();
  const listAtom = peerLinkEnvironment.list({ environmentId: props.environmentId, input: {} });
  const result = useAtomValue(listAtom);
  const links =
    result._tag === "Failure" ? [] : (AsyncResult.getOrElse(result, () => null)?.links ?? []);
  const [nowMs, setNowMs] = useState(Date.now);

  // Links change outside this client and the shared list only revalidates when built, so
  // showing the screen and returning to the app ask again. Expiry text follows the clock.
  useEffect(() => {
    if (!focused) return;
    const askAgain = () => {
      if (!registry.get(listAtom).waiting) registry.refresh(listAtom);
      setNowMs(Date.now());
    };
    askAgain();
    const timer = setInterval(() => setNowMs(Date.now()), 60_000);
    const stop = onAppStateChange((state) => {
      if (state === "active") askAgain();
    });
    return () => {
      clearInterval(timer);
      stop();
    };
  }, [focused, listAtom, registry]);

  if (links.length === 0) return null;
  const now = DateTime.makeUnsafe(nowMs);
  return (
    <View layout={{ paddingTop: 20 }}>
      <GroupedSection title={m(msg`Linked from ${{ environment: props.environmentLabel }}`)}>
        {links.map((link) => {
          const health = peerLinkHealth(link, now);
          const status =
            health.kind === "expired"
              ? m(msg("Expired. Link it again with a new pairing code."))
              : health.kind === "unreachable"
                ? (health.detail ?? m(msg("Not answering right now.")))
                : health.kind === "failing"
                  ? health.detail
                  : health.expiresInDays !== null
                    ? m(
                        msg`${plural(
                          { count: health.expiresInDays },
                          {
                            one: part`Expires in ${{ count: health.expiresInDays }} day`,
                            other: part`Expires in ${{ count: health.expiresInDays }} days`,
                          },
                        )}`,
                      )
                    : m(msg("Reachable"));
          const healthy = health.kind === "reachable" && health.expiresInDays === null;
          return (
            <View
              key={link.environmentId}
              layout={{
                gap: 2,
                paddingLeft: 18,
                paddingRight: 18,
                paddingTop: 14,
                paddingBottom: 14,
              }}
            >
              <Text fontSize={16} fontWeight="bold" color={theme.foreground} numberOfLines={1}>
                {link.label}
              </Text>
              <Text
                fontSize={12}
                color={healthy ? theme.secondary : theme.danger}
                numberOfLines={2}
              >
                {status}
              </Text>
            </View>
          );
        })}
      </GroupedSection>
    </View>
  );
}
