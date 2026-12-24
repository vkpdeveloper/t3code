import type { ServerProvider } from "@t3tools/contracts/server";
import { CHATGPT_USAGE_URL, usesChatGptSharing } from "@t3tools/shared/usageLimits";
import { msg } from "gt-i18n";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import { openUrl } from "../../platform/native.ts";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { showAlert } from "../../ui/uikit.ts";
import { ProviderIcon } from "./ProviderIcon.tsx";

/** apps/mobile's ChatGptSharingStatus: Codex usage is billed to the signed-in ChatGPT plan. */
export function ChatGptSharingStatus(props: { readonly provider: ServerProvider | null }) {
  const theme = useTheme();
  const m = useMessages();
  if (!usesChatGptSharing(props.provider)) return null;
  const email = props.provider?.auth.email;
  return (
    <View
      layout={{
        flexDirection: "row",
        alignItems: "center",
        justifyContent: "space-between",
        gap: 12,
        paddingLeft: 6,
        paddingRight: 6,
      }}
    >
      <Pressable
        onPress={() =>
          void showAlert(
            m(msg("ChatGPT sharing is on")),
            [
              email,
              m(
                msg(
                  "Eligible usage uses your ChatGPT plan. Credit settings and limits are managed in ChatGPT.",
                ),
              ),
              m(
                msg(
                  "Fast and Ultrafast are unavailable with this ChatGPT connection. Use an existing Codex CLI login for speed options your account supports.",
                ),
              ),
            ]
              .filter(Boolean)
              .join("\n\n"),
          )
        }
        layout={{ flexDirection: "row", alignItems: "center", gap: 8, minHeight: 44 }}
      >
        <ProviderIcon driver="codex" size={14} />
        <Text fontSize={12} color={theme.muted}>
          {m(msg("Using ChatGPT plan"))}
        </Text>
      </Pressable>
      <Pressable
        onPress={() => openUrl(CHATGPT_USAGE_URL)}
        layout={{ minHeight: 44, justifyContent: "center" }}
      >
        <Text fontSize={12} fontWeight="medium" color={theme.primary}>
          {m(msg("Manage usage"))}
        </Text>
      </Pressable>
    </View>
  );
}
