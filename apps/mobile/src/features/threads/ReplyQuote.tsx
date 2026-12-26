import { requestThreadMessageJump } from "@t3tools/client-runtime/thread-message-jump";
import type { ResponseContextRecord } from "@t3tools/contracts/composerContext";
import { useGT } from "gt-react-native";
import { Pressable, View } from "react-native";

import { SymbolView } from "../../components/ui/AppSymbol";
import { AppText as Text } from "../../components/ui/AppText";
import { scopedThreadKey } from "../../lib/scopedEntities";

const flat = (text: string) => text.replace(/\s+/g, " ").trim();

/** The message a sent reply answers, a small bubble over the reply's own. Tapping it goes there. */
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
      hitSlop={{ top: 8 }}
      className="rounded-2xl bg-subtle px-3 py-1.5 active:opacity-70"
    >
      <Text numberOfLines={2} className="text-sm text-foreground-secondary">
        {flat(citation.text)}
      </Text>
    </Pressable>
  );
}

/** The message the draft replies to, above the composer, until it is sent or cancelled. */
export function ComposerReplyCard(props: {
  readonly reply: ResponseContextRecord;
  /** Who wrote the message unless `reply.author` says it was the user. */
  readonly botName: string;
  readonly onCancel: () => void;
}) {
  const gt = useGT();
  return (
    <View className="mb-2 flex-row items-center gap-2 rounded-2xl bg-grouped-card py-2 pl-3 pr-1 shadow-sm shadow-black/10">
      <View className="w-0.5 self-stretch rounded-full bg-foreground-muted" />
      <View className="min-w-0 flex-1">
        <Text numberOfLines={1} className="font-t3-medium text-xs text-foreground">
          {props.reply.author === "user"
            ? gt`Replying to yourself`
            : gt`Replying to ${{ name: props.botName }}`}
        </Text>
        <Text numberOfLines={2} className="text-sm text-foreground-secondary">
          {flat(props.reply.citation.text)}
        </Text>
      </View>
      <Pressable
        accessibilityRole="button"
        accessibilityLabel={gt`Cancel reply`}
        onPress={props.onCancel}
        className="-my-1 size-11 items-center justify-center rounded-full active:bg-subtle"
      >
        <SymbolView name="xmark" size={14} tintColorClassName="accent-icon-muted" />
      </Pressable>
    </View>
  );
}
