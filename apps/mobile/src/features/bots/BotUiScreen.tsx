import { readBotUiAction } from "@t3tools/client-runtime/bots";
import type { StaticScreenProps } from "@react-navigation/native";
import { T, useGT } from "gt-react-native";
import { useEffect, useRef, useState } from "react";
import { View, type GestureResponderEvent } from "react-native";
import { WebView, type WebViewMessageEvent } from "react-native-webview";

import { AppText as Text } from "../../components/ui/AppText";
import { EmptyState } from "../../components/ui/EmptyState";
import { useContentTopInset } from "../../components/ui/useBarInset";
import { webViewDecelerationRate } from "../../lib/webViewDecelerationRate";
import type { EnvironmentBot } from "../../state/bots";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { FilePreviewLoading } from "../files/FilePreviewFeedback";
import { BotPage } from "./BotPage";
import type { BotRouteParams } from "./botRoutes";
import { useBotUi } from "./botUi";

const SENT_ACKNOWLEDGEMENT_MS = 2_000;
// Like a browser's transient activation: a press counts for this long.
const PRESS_COUNTS_MS = 5_000;
// A touch that travels further than this was a scroll, not a press.
const PRESS_SLOP = 10;

/**
 * Bot pages are written for web, where they post to their parent frame. Here the page is the top
 * frame, so its posts reach its own window; this forwards the ones shaped like an action.
 */
const FORWARD_ACTIONS_SCRIPT = `(function () {
  var bridge = window.ReactNativeWebView;
  if (!bridge) return;
  window.addEventListener("message", function (event) {
    if (event.source !== window || !event.data || event.data.type !== "t3-bot-action") return;
    try { bridge.postMessage(JSON.stringify(event.data)); } catch (error) {}
  });
})();
true;`;

/** The folder the signed URL serves: the page and the files beside it. */
const pageFolder = (url: string) => {
  try {
    return new URL(".", url).href;
  } catch {
    return null;
  }
};

export function BotUiScreen(props: StaticScreenProps<BotRouteParams>) {
  return (
    <BotPage params={props.route.params} title={(entry) => entry.bot.name} scrolls>
      {(entry) => <BotUiBody entry={entry} />}
    </BotPage>
  );
}

function BotUiBody(props: { readonly entry: EnvironmentBot }) {
  const gt = useGT();
  const { state } = useBotUi(props.entry);
  // Holds the loaded URL while the next one is minted, so the page swaps only once it is ready.
  const [shownUrl, setShownUrl] = useState<string | null>(null);
  if (state._tag === "Success" && state.url !== shownUrl) setShownUrl(state.url);
  if (shownUrl !== null) return <BotUiFrame entry={props.entry} url={shownUrl} />;
  if (state._tag === "Failure") {
    return (
      <EmptyState
        variant="plain"
        title={gt`No page right now`}
        detail={gt`Ask the bot to make one, or check that its machine is connected.`}
      />
    );
  }
  return <FilePreviewLoading message={gt`Opening the page...`} background="card" />;
}

function BotUiFrame(props: { readonly entry: EnvironmentBot; readonly url: string }) {
  const headerInset = useContentTopInset();
  const { entry, url } = props;
  const sendAction = useAtomCommand(serverEnvironment.sendBotUiAction, "bot page action");
  const [sentAt, setSentAt] = useState<number | null>(null);
  // Set from React Native's own touch events, which page scripts cannot fake.
  const touch = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const pressedAt = useRef(0);
  const folder = pageFolder(url);

  const onTouchStart = (event: GestureResponderEvent) => {
    touch.current = { x: event.nativeEvent.pageX, y: event.nativeEvent.pageY, moved: false };
  };
  const onTouchMove = (event: GestureResponderEvent) => {
    const start = touch.current;
    if (start === null) return;
    if (
      Math.abs(event.nativeEvent.pageX - start.x) > PRESS_SLOP ||
      Math.abs(event.nativeEvent.pageY - start.y) > PRESS_SLOP
    ) {
      start.moved = true;
    }
  };
  const onTouchEnd = () => {
    if (touch.current?.moved === false) pressedAt.current = Date.now();
    touch.current = null;
  };
  const onMessage = (event: WebViewMessageEvent) => {
    // A page script can post on its own; only a press the user just made wakes the bot.
    if (Date.now() - pressedAt.current > PRESS_COUNTS_MS) return;
    let message: unknown;
    try {
      message = JSON.parse(event.nativeEvent.data);
    } catch {
      return;
    }
    const action = readBotUiAction(message);
    if (action === null) return;
    void sendAction({
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, ...action },
    }).then((result) => {
      if (result._tag === "Success") setSentAt(Date.now());
    });
  };
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- hides the sent acknowledgement after a moment
  useEffect(() => {
    if (sentAt === null) return;
    const timer = setTimeout(() => setSentAt(null), SENT_ACKNOWLEDGEMENT_MS);
    return () => clearTimeout(timer);
  }, [sentAt]);

  return (
    <View
      className="relative flex-1 bg-card"
      onTouchStart={onTouchStart}
      onTouchMove={onTouchMove}
      onTouchEnd={onTouchEnd}
      onTouchCancel={() => {
        touch.current = null;
      }}
    >
      <WebView
        source={{ uri: url }}
        contentInsetAdjustmentBehavior="automatic"
        decelerationRate={webViewDecelerationRate}
        // The app signs in with tokens it never hands to a web view; no cookie or storage of
        // the app's reaches the page, and it stays inside the folder its URL serves.
        sharedCookiesEnabled={false}
        thirdPartyCookiesEnabled={false}
        domStorageEnabled={false}
        allowFileAccess={false}
        allowsLinkPreview={false}
        setSupportMultipleWindows={false}
        javaScriptCanOpenWindowsAutomatically={false}
        originWhitelist={["*"]}
        onShouldStartLoadWithRequest={(request) =>
          folder !== null && request.url.startsWith(folder)
        }
        injectedJavaScriptBeforeContentLoaded={FORWARD_ACTIONS_SCRIPT}
        onMessage={onMessage}
        style={{ flex: 1, backgroundColor: "transparent" }}
      />
      {sentAt === null ? null : (
        <View
          pointerEvents="none"
          className="absolute right-3 rounded-lg border border-border bg-card px-2.5 py-1"
          style={{ top: headerInset + 12 }}
          accessibilityLiveRegion="polite"
        >
          <Text className="text-xs text-foreground">
            <T>Sent</T>
          </Text>
        </View>
      )}
    </View>
  );
}
