import { RegistryContext, useAtomValue } from "@effect/atom-react";
import * as Atom from "effect/reactivity/Atom";
import { msg } from "gt-i18n";
import { useEffect, useLayoutEffect, useState, useRef } from "react";
import { Platform } from "nitro-ui-core";
import {
  createBottomTabNavigator,
  createStackNavigator,
  NavigationContainer,
  type StackNavigationProp,
  useNavigation,
} from "nitro-ui-navigation";
import pullRequestIcon from "./assets/pull-request.png";
import barChartFillIcon from "./ui/icons/pierre/bar-chart-fill.svg";
import barChartIcon from "./ui/icons/pierre/bar-chart.svg";
import commentFillIcon from "./ui/icons/pierre/comment-fill.svg";
import commentIcon from "./ui/icons/pierre/comment.svg";
import gearFillIcon from "./ui/icons/pierre/gear-fill.svg";
import gearIcon from "./ui/icons/pierre/gear.svg";
import pierrePullRequestFillIcon from "./ui/icons/pierre/pull-request-fill.svg";
import pierrePullRequestIcon from "./ui/icons/pierre/pull-request.svg";
import squircleDotFillIcon from "./ui/icons/pierre/squircle-dot-fill.svg";
import squircleDotIcon from "./ui/icons/pierre/squircle-dot.svg";
import { pierreSymbolIcons } from "./ui/icons/pierreSymbols.ts";
import { installStoreUpdateChecks } from "./features/appStore/storeUpdate.ts";
import { ConnectDeviceApprovalCoordinator } from "./features/connection/ConnectDeviceApprovalCoordinator.tsx";
import { installPermissionUpdateNotice } from "./features/connection/permissionUpdateNotice.ts";
import { WelcomeCoordinator } from "./features/connection/WelcomeCoordinator.tsx";
import { installBotInAppNotices } from "./features/bots/botInAppNotices.ts";
import { BotNotificationHost } from "./features/bots/BotNotificationHost.tsx";
import { HomeScreen } from "./features/home/HomeScreen.tsx";
import { IssuesScreen } from "./features/issues/IssuesScreen.tsx";
import { HardwareKeyboardCommandProvider } from "./features/keyboard/HardwareKeyboardCommandProvider.tsx";
import { ForgeListScreen } from "./features/forge/forgeList.tsx";
import { MachineScreen } from "./features/machines/MachineScreen.tsx";
import { MachinesScreen } from "./features/machines/MachinesScreen.tsx";
import { SettingsTab } from "./features/settings/SettingsTab.tsx";
import { installIncomingShareRuntime } from "./features/sharing/incomingShareRuntime.ts";
import { installAgentThreadRowLayout } from "./features/home/agentThreadRowLayout.ts";
import { installAppShortcuts } from "./features/shortcuts/appShortcutsRuntime.ts";
import { installAppIntents } from "./features/intents/intentsRuntime.ts";
import { installAndroidBots, republishAndroidBots } from "./features/notifications/androidBots.ts";
import { GlobalVoiceInputControl } from "./features/voice/GlobalVoiceInputControl.tsx";
import { UsageAccountScreen } from "./features/usage/UsageAccountScreen.tsx";
import { UsageScreen } from "./features/usage/UsageScreen.tsx";
import { WrappedScreen } from "./features/wrapped/WrappedScreen.tsx";
import { WidgetSyncCoordinator } from "./widgets/WidgetSyncCoordinator.tsx";
import { useMessages, useLocale } from "./i18n/messages.ts";
import { createSheetSplitNavigator } from "./navigation/createSheetSplitNavigator.tsx";
import { PresentedOverlayContext } from "./navigation/createSheetStackNavigator.tsx";
import { detailScreens, taskEditorScreens } from "./navigation/detailScreens.tsx";
import {
  NAVIGATION_TAB_LABELS,
  type NavigationTab,
  visibleNavigationTabs,
} from "./navigation/navigationTabs.ts";
import { routePresentation } from "./navigation/routePresentations.ts";
import {
  attachRootNavigation,
  awayFromStartTabAtom,
  flushRootNavigation,
  installAppLinks,
  openNewChatWithDraft,
  recordRootNavigationState,
  returnToStartTab,
  syncComposeTabVisibility,
} from "./navigation/rootNavigation.ts";
import { SplitEmptyDetail } from "./navigation/SplitEmptyDetail.tsx";
import { subscribeTabSplitLayout } from "./navigation/splitView.ts";
import type {
  RootRoutes,
  TabRoutes,
  TabStackRoutes,
  UsageRoutes,
  MachinesRoutes,
} from "./routes.ts";
import { beginNewChat, restoreUnsentNewChats } from "./state/newChat.ts";
import { preferencesAtom, preferencesLoadedAtom } from "./state/preferences.ts";
import { installIdleThreadPages } from "./state/threads.ts";
import { appAtomRegistry } from "./state/registry.ts";
import { workspaceConnections } from "./state/threadList.ts";
import { installMovedThreadDrafts } from "./state/threadRun.ts";
import { onAppStateChange } from "./platform/deviceSignals.ts";
import { flushComposerDrafts } from "./state/composerDrafts.ts";
import { useAppearanceTypography } from "./ui/fonts.ts";
import { buildAndroidChromeConfigJson, useTheme } from "./ui/theme.ts";
import { installComposeTab, setAlertButtonTitles, setAndroidNavigationStyle } from "./ui/uikit.ts";

const Tabs = createBottomTabNavigator<TabRoutes>();
const RootStack = createStackNavigator<RootRoutes>();
const UsageStack = createStackNavigator<UsageRoutes>();
const MachinesStack = createStackNavigator<MachinesRoutes>();
// Tab roots sit in native split navigators (collapsing to a single stack on phones and expanding
// to sidebar + detail columns on iPad, iPhone Duo, foldables, and tablets).
const TabStack = createSheetSplitNavigator<TabStackRoutes>();

/** Selector-scoped visible tab list so unrelated preference changes never re-render TabsScreen. */
const visibleTabsKeyAtom = Atom.map(preferencesAtom, (prefs) =>
  visibleNavigationTabs(prefs.navigationTabOrder, prefs.hiddenNavigationTabs).join(","),
).pipe(Atom.keepAlive);

function ChatsTab() {
  const m = useMessages();
  return (
    <TabStack.Navigator
      tabName="Chats"
      initialRouteName="Chats"
      screenOptions={routePresentation}
      placeholder={<SplitEmptyDetail kind="chats" />}
    >
      <TabStack.Screen
        name="Chats"
        component={HomeScreen}
        options={{ title: m(msg({ context: "navigation tab, list of chat threads" })`Chats`) }}
      />
      {detailScreens(m)}
      {taskEditorScreens(m)}
    </TabStack.Navigator>
  );
}

function PullRequestsTab() {
  const m = useMessages();
  return (
    <TabStack.Navigator
      tabName="PullRequests"
      initialRouteName="PullRequestList"
      screenOptions={routePresentation}
      placeholder={<SplitEmptyDetail kind="forge" />}
    >
      <TabStack.Screen
        name="PullRequestList"
        component={ForgeListScreen}
        options={{ title: m(msg("Pull requests")) }}
      />
      {detailScreens(m)}
      {taskEditorScreens(m)}
    </TabStack.Navigator>
  );
}

function IssuesTab() {
  const m = useMessages();
  return (
    <TabStack.Navigator
      tabName="IssuesTab"
      initialRouteName="IssueList"
      screenOptions={routePresentation}
      placeholder={<SplitEmptyDetail kind="issues" />}
    >
      <TabStack.Screen
        name="IssueList"
        component={IssuesScreen}
        options={{ title: m(msg({ context: "screen title, list of issues" })`Issues`) }}
      />
      {detailScreens(m)}
      {taskEditorScreens(m)}
    </TabStack.Navigator>
  );
}

function UsageTab() {
  const m = useMessages();
  return (
    <UsageStack.Navigator initialRouteName="Usage">
      <UsageStack.Screen
        name="Usage"
        component={UsageScreen}
        options={{ title: m(msg({ context: "navigation tab, provider usage limits" })`Usage`) }}
      />
      <UsageStack.Screen
        name="UsageAccount"
        component={UsageAccountScreen}
        options={{ title: m(msg({ context: "screen title" })`Account`) }}
      />
      <UsageStack.Screen
        name="Wrapped"
        component={WrappedScreen}
        options={{ title: m(msg("Wrapped 2026")) }}
      />
    </UsageStack.Navigator>
  );
}

function MachinesTab() {
  const m = useMessages();
  return (
    <MachinesStack.Navigator initialRouteName="Machines">
      <MachinesStack.Screen
        name="Machines"
        component={MachinesScreen}
        options={{
          title: m(msg({ context: "screen title, list of the user's computers" })`Machines`),
        }}
      />
      <MachinesStack.Screen
        name="Machine"
        component={MachineScreen}
        options={{ title: m(msg({ context: "page title for one computer" })`Machine`) }}
      />
    </MachinesStack.Navigator>
  );
}

// One element, so the sheets that draw it over themselves never re-render for it.
const BOT_NOTICE_HOST = <BotNotificationHost />;

const ROUTE_FOR_TAB: Readonly<Record<NavigationTab, keyof TabRoutes>> = {
  threads: "Chats",
  pullRequests: "PullRequests",
  issues: "IssuesTab",
  usage: "UsageTab",
  machines: "MachinesTab",
};

export function App() {
  // Restore unsent threads once navigation mounts.
  useEffect(() => {
    installAppLinks();
    void restoreUnsentNewChats();
    // iOS can suspend the app before a debounced draft save runs.
    const stopDraftFlush = onAppStateChange((state) => {
      if (state === "active") void restoreUnsentNewChats();
      else void flushComposerDrafts();
    });
    const stopShortcuts = installAppShortcuts();
    const stopIntents = installAppIntents();
    const stopShares = installIncomingShareRuntime();
    const stopSplitSync = subscribeTabSplitLayout(syncComposeTabVisibility);
    const stopPermissionNotice = installPermissionUpdateNotice();
    const stopAgentRowLayout = installAgentThreadRowLayout();
    const stopBotNotices = installBotInAppNotices();
    const stopAndroidBots = installAndroidBots();
    const stopMovedThreadDrafts = installMovedThreadDrafts();
    const stopIdleThreadPages = installIdleThreadPages();
    const stopStoreUpdateChecks = installStoreUpdateChecks();
    return () => {
      stopPermissionNotice();
      stopMovedThreadDrafts();
      stopIdleThreadPages();
      stopStoreUpdateChecks();
      stopDraftFlush();
      stopAgentRowLayout();
      stopBotNotices();
      stopAndroidBots();
      stopShortcuts();
      stopIntents();
      stopShares();
      stopSplitSync();
    };
  }, []);

  return (
    <RegistryContext.Provider value={appAtomRegistry}>
      <ConnectDeviceApprovalCoordinator />
      <WidgetSyncCoordinator />
      {Platform.OS === "android" ? <AndroidBotsLanguage /> : null}
      <PresentedOverlayContext.Provider value={BOT_NOTICE_HOST}>
        <NavigationContainer
          ref={attachRootNavigation}
          onReady={flushRootNavigation}
          // Compact stacks hide the tab bar over pushed screens; expanded split views keep it beside
          // the sidebar (hiding on iOS only when the user collapses the sidebar into detail-only).
          onStateChange={() => {
            syncComposeTabVisibility();
            recordRootNavigationState();
          }}
        >
          <RootStack.Navigator initialRouteName="Tabs">
            <RootStack.Screen name="Tabs" component={TabsScreen} options={{ headerShown: false }} />
          </RootStack.Navigator>
        </NavigationContainer>
        <WelcomeCoordinator />
      </PresentedOverlayContext.Provider>
      {BOT_NOTICE_HOST}
      <GlobalVoiceInputControl />
      <HardwareKeyboardCommandProvider />
    </RegistryContext.Provider>
  );
}

/** Android shows the bots' words from the last publish, so a language switch republishes them. */
function AndroidBotsLanguage() {
  const locale = useLocale();
  const published = useRef(locale);
  useEffect(() => {
    if (published.current === locale) return;
    published.current = locale;
    republishAndroidBots();
  }, [locale]);
  return null;
}

function NativeChromeSync() {
  const theme = useTheme();
  const { uiFonts } = useAppearanceTypography();
  const hasConnections = useAtomValue(
    workspaceConnections.environmentsAtom,
    (envs) => envs.length > 0,
  );
  useEffect(() => {
    try {
      setAndroidNavigationStyle(
        buildAndroidChromeConfigJson({
          theme,
          hasConnections,
          uiFont: uiFonts.regular,
          uiFontMedium: uiFonts.medium,
        }),
      );
    } catch {
      // Non-fatal on stub runtimes.
    }
  }, [theme, hasConnections, uiFonts]);
  return null;
}

/** Android's Back goes to the tab the app opens on before it leaves the app. */
function AndroidTabsBack() {
  const navigation = useNavigation<StackNavigationProp<RootRoutes>>();
  const away = useAtomValue(awayFromStartTabAtom);
  useLayoutEffect(() => {
    navigation.setOptions({ onAndroidBackPress: away ? returnToStartTab : undefined });
  }, [away, navigation]);
  return null;
}

function TabsScreen() {
  const m = useMessages();
  const visibleTabsKey = useAtomValue(visibleTabsKeyAtom);
  const visibleTabs = (
    visibleTabsKey ? visibleTabsKey.split(",") : []
  ) as ReadonlyArray<NavigationTab>;
  // Saved tabs arrive after the first render and remount the navigator. Only a change after that,
  // which the user makes in Settings, keeps them on Settings.
  const preferencesLoaded = useAtomValue(preferencesLoadedAtom);
  const [launchTabsKey, setLaunchTabsKey] = useState<string>();
  const [tabsEdited, setTabsEdited] = useState(false);
  if (preferencesLoaded && launchTabsKey === undefined) setLaunchTabsKey(visibleTabsKey);
  else if (launchTabsKey !== undefined && launchTabsKey !== visibleTabsKey && !tabsEdited)
    setTabsEdited(true);
  const homeTab = visibleTabs.includes("threads") ? "threads" : visibleTabs[0];
  const initialRouteName: keyof TabRoutes =
    tabsEdited || !homeTab ? "SettingsTab" : ROUTE_FOR_TAB[homeTab];

  const composeTitle = m(msg("New chat"));
  const cancelTitle = m(msg("Cancel"));
  const okTitle = m(msg("OK"));

  // The compose button floats beside the native tab bar (T3UIKit), like apps/mobile's. Installing
  // it decides whether the system tab bar shows, which has to be settled before UIKit first lays
  // the tabs out: decided later, the iPhone Duo's rail comes up without its tabs. A layout effect
  // is queued before that first pass; a passive effect lands on either side of it.
  useLayoutEffect(() => {
    const activeTabs = (
      visibleTabsKey ? visibleTabsKey.split(",") : []
    ) as ReadonlyArray<NavigationTab>;
    // Selected-state symbols per tab, in active tab order: Chats fills its bubble like apps/mobile.
    const selectedSymbols = activeTabs.map((tab) => (tab === "threads" ? "text.bubble.fill" : ""));
    installComposeTab(composeTitle, "square.and.pencil", selectedSymbols, () => {
      beginNewChat();
      openNewChatWithDraft();
    });
  }, [composeTitle, visibleTabsKey]);

  useEffect(() => setAlertButtonTitles(cancelTitle, okTitle), [cancelTitle, okTitle]);

  return (
    <>
      {Platform.OS === "android" ? <NativeChromeSync /> : null}
      {Platform.OS === "android" ? <AndroidTabsBack /> : null}
      <Tabs.Navigator key={visibleTabsKey} initialRouteName={initialRouteName}>
        {visibleTabs.map((tab) => {
          switch (tab) {
            case "threads":
              return (
                <Tabs.Screen
                  key="Chats"
                  name="Chats"
                  component={ChatsTab}
                  options={{
                    title: m(NAVIGATION_TAB_LABELS.threads),
                    tabBarIcon: Platform.select({
                      ios: { sfSymbol: "text.bubble" },
                      android: commentIcon,
                    }),
                    tabBarSelectedIcon: Platform.select({
                      ios: undefined,
                      android: commentFillIcon,
                    }),
                  }}
                />
              );
            case "pullRequests":
              return (
                <Tabs.Screen
                  key="PullRequests"
                  name="PullRequests"
                  component={PullRequestsTab}
                  options={{
                    title: m(NAVIGATION_TAB_LABELS.pullRequests),
                    tabBarIcon: Platform.select({
                      ios: pullRequestIcon,
                      android: pierrePullRequestIcon,
                    }),
                    tabBarSelectedIcon: Platform.select({
                      ios: undefined,
                      android: pierrePullRequestFillIcon,
                    }),
                  }}
                />
              );
            case "issues":
              return (
                <Tabs.Screen
                  key="IssuesTab"
                  name="IssuesTab"
                  component={IssuesTab}
                  options={{
                    title: m(NAVIGATION_TAB_LABELS.issues),
                    tabBarIcon: Platform.select({
                      ios: { sfSymbol: "smallcircle.filled.circle" },
                      android: squircleDotIcon,
                    }),
                    tabBarSelectedIcon: Platform.select({
                      ios: undefined,
                      android: squircleDotFillIcon,
                    }),
                  }}
                />
              );
            case "usage":
              return (
                <Tabs.Screen
                  key="UsageTab"
                  name="UsageTab"
                  component={UsageTab}
                  options={{
                    title: m(NAVIGATION_TAB_LABELS.usage),
                    tabBarIcon: Platform.select({
                      ios: { sfSymbol: "chart.bar.xaxis" },
                      android: barChartIcon,
                    }),
                    tabBarSelectedIcon: Platform.select({
                      ios: undefined,
                      android: barChartFillIcon,
                    }),
                  }}
                />
              );
            case "machines":
              return (
                <Tabs.Screen
                  key="MachinesTab"
                  name="MachinesTab"
                  component={MachinesTab}
                  options={{
                    title: m(NAVIGATION_TAB_LABELS.machines),
                    tabBarIcon: Platform.select({
                      ios: { sfSymbol: "desktopcomputer" },
                      android: pierreSymbolIcons["desktopcomputer"],
                    }),
                  }}
                />
              );
          }
        })}
        <Tabs.Screen
          key="SettingsTab"
          name="SettingsTab"
          component={SettingsTab}
          options={{
            title: m(msg("Settings")),
            tabBarIcon: Platform.select({
              ios: { sfSymbol: "gearshape" },
              android: gearIcon,
            }),
            tabBarSelectedIcon: Platform.select({
              ios: undefined,
              android: gearFillIcon,
            }),
          }}
        />
      </Tabs.Navigator>
    </>
  );
}
