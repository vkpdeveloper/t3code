import type { ResponseContextRecord } from "@t3tools/contracts";
import { useGT } from "gt-react-native";
import { Pressable, View } from "react-native";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { scopedThreadKey } from "../../lib/scopedEntities";
import { requestThreadMessageJump } from "./threadMessageJump";

const flat = (text: string) => text.replace(/\s+/g, " ").trim();

/** The message a sent reply answers, on top of the reply's bubble. Tapping it goes there. */
export function SentReplyQuote(props: { readonly reply: ResponseContextRecord }) {
  const gt = useGT();
  const { citation } = props.reply;
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={gt`Go to the message this replies to`}
      onPress={() =>
        requestThreadMessageJump(
          scopedThreadKey(citation.environmentId, citation.threadId),
          citation.messageId,
        )
      }
      className="flex-row gap-2 rounded-xl bg-user-bubble-foreground/10 py-1.5 pl-2 pr-2.5 active:opacity-70"
    >
      <View className="w-0.5 rounded-full bg-user-bubble-foreground/60" />
      <Text numberOfLines={2} className="min-w-0 flex-1 text-sm text-user-bubble-foreground-muted">
        {flat(citation.text)}
      </Text>
    </Pressable>
  );
}

/** The message the draft replies to, above the composer, until it is sent or cancelled. */
export function ComposerReplyCard(props: {
  readonly reply: ResponseContextRecord;
  readonly onCancel: () => void;
}) {
  const gt = useGT();
  return (
    <View className="mb-2 flex-row items-center gap-2 rounded-2xl bg-grouped-card py-2 pl-3 pr-1 shadow-sm shadow-black/10">
      <View className="w-0.5 self-stretch rounded-full bg-foreground-muted" />
      <Text numberOfLines={2} className="min-w-0 flex-1 text-sm text-foreground-secondary">
        {flat(props.reply.citation.text)}
      </Text>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={gt`Cancel reply`}
        hitSlop={6}
        onPress={props.onCancel}
        className="size-8 items-center justify-center rounded-full active:bg-subtle"
      >
        <SymbolView name="xmark" size={14} tintColorClassName="accent-icon-muted" />
      </Pressable>
    </View>
  );
}
