import { useAtomValue } from "@effect/atom-react";
import { msg } from "gt-i18n";
import { Text, View } from "nitro-ui-renderer";

import { useMessages } from "../../i18n/messages.ts";
import {
  DEFAULT_NAVIGATION_TAB_CAPACITY,
  enabledNavigationTabs,
  moveNavigationTab,
  NAVIGATION_TAB_ORDER,
  NAVIGATION_TAB_SETTINGS_LABELS,
  resolveHiddenNavigationTabs,
  resolveNavigationTabOrder,
  toggleNavigationTabVisibility,
  type NavigationTab,
} from "../../navigation/navigationTabs.ts";
import { preferencesAtom, savePreferences } from "../../state/preferences.ts";
import { Button } from "../../ui/Button.tsx";
import { GroupedSection } from "../../ui/Grouped.tsx";
import { Icon } from "../../ui/Icon.tsx";
import { Pressable } from "../../ui/Pressable.tsx";
import { useTheme } from "../../ui/theme.ts";
import { MIN_TOUCH_TARGET } from "../../ui/touchTarget.ts";
import { useTextRoles } from "../../ui/typography.ts";
import { Note, ROW_INSET, SettingsPage } from "./controls.tsx";

export const NAVIGATION_TAB_ICONS: Readonly<Record<NavigationTab, string>> = {
  threads: "text.bubble",
  pullRequests: "arrow.triangle.pull",
  usage: "chart.bar.xaxis",
  issues: "smallcircle.filled.circle",
  machines: "desktopcomputer",
};

/** The space around an IconActionButton's circle that also takes the tap. */
const ICON_BUTTON_MARGIN = (MIN_TOUCH_TARGET - 34) / 2;

function IconActionButton(props: {
  readonly icon: string;
  readonly disabled?: boolean;
  readonly onPress: () => void;
}) {
  const theme = useTheme();
  const disabled = props.disabled === true;
  return (
    <Pressable
      onPress={props.onPress}
      disabled={disabled}
      layout={{
        width: MIN_TOUCH_TARGET,
        height: MIN_TOUCH_TARGET,
        justifyContent: "center",
        alignItems: "center",
      }}
      style={{ cornerRadius: MIN_TOUCH_TARGET / 2, opacity: disabled ? 0.35 : 1 }}
    >
      <View
        layout={{ width: 34, height: 34, justifyContent: "center", alignItems: "center" }}
        style={{ background: theme.screen, cornerRadius: 17 }}
      >
        <Icon name={props.icon} size={15} color={theme.foreground} />
      </View>
    </Pressable>
  );
}

export function NavigationTabsScreen() {
  const m = useMessages();
  const theme = useTheme();
  const size = useTextRoles();
  const preferences = useAtomValue(preferencesAtom);
  const order = resolveNavigationTabOrder(preferences.navigationTabOrder);
  const hidden = resolveHiddenNavigationTabs(preferences.hiddenNavigationTabs);
  const enabled = enabledNavigationTabs(
    preferences.navigationTabOrder,
    preferences.hiddenNavigationTabs,
  );
  const capacity = DEFAULT_NAVIGATION_TAB_CAPACITY;
  const isDefault =
    hidden.length === 0 && order.every((tab, index) => tab === NAVIGATION_TAB_ORDER[index]);

  return (
    <SettingsPage>
      <Note>
        {m(
          msg(
            "The bottom bar shows the first three enabled sections alongside Settings. Remaining sections appear at the top of Settings. Hidden sections appear only here. Settings always stays last. Saved on this device.",
          ),
        )}
      </Note>
      <GroupedSection title={m(msg("Tab order"))}>
        {order.map((tab, index) => {
          const isHidden = hidden.includes(tab);
          const enabledIndex = enabled.indexOf(tab);
          const status = isHidden
            ? m(msg({ context: "navigation tab visibility status" })`Hidden`)
            : enabledIndex >= 0 && enabledIndex < capacity
              ? m(msg`Tab ${{ position: enabledIndex + 1 }}`)
              : m(msg("In Settings"));
          return (
            <View
              key={tab}
              layout={{
                flexDirection: "row",
                alignItems: "center",
                gap: 10,
                minHeight: 64,
                paddingLeft: ROW_INSET,
                paddingRight: ROW_INSET - ICON_BUTTON_MARGIN,
                paddingTop: 8,
                paddingBottom: 8,
              }}
            >
              <Icon
                name={NAVIGATION_TAB_ICONS[tab]}
                size={20}
                color={isHidden ? theme.tertiary : theme.icon}
              />
              <View layout={{ flex: 1, gap: 2 }}>
                <Text
                  fontSize={size("body")}
                  color={isHidden ? theme.secondary : theme.foreground}
                  numberOfLines={1}
                  iosRenderer="core-text"
                >
                  {m(NAVIGATION_TAB_SETTINGS_LABELS[tab])}
                </Text>
                <Text
                  fontSize={size("caption")}
                  color={theme.secondary}
                  numberOfLines={1}
                  iosRenderer="core-text"
                >
                  {status}
                </Text>
              </View>
              <View layout={{ flexDirection: "row" }}>
                <IconActionButton
                  icon={isHidden ? "eye.slash" : "eye"}
                  onPress={() => {
                    void savePreferences({
                      hiddenNavigationTabs: toggleNavigationTabVisibility(
                        preferences.hiddenNavigationTabs,
                        tab,
                      ),
                    });
                  }}
                />
                <IconActionButton
                  icon="arrow.up"
                  disabled={index === 0}
                  onPress={() => {
                    void savePreferences({
                      navigationTabOrder: moveNavigationTab(order, tab, index - 1),
                    });
                  }}
                />
                <IconActionButton
                  icon="arrow.down"
                  disabled={index === order.length - 1}
                  onPress={() => {
                    void savePreferences({
                      navigationTabOrder: moveNavigationTab(order, tab, index + 1),
                    });
                  }}
                />
              </View>
            </View>
          );
        })}
      </GroupedSection>
      <Button
        label={m(msg("Reset tabs"))}
        tone="secondary"
        disabled={isDefault}
        onPress={() => {
          void savePreferences({ navigationTabOrder: [], hiddenNavigationTabs: [] });
        }}
      />
    </SettingsPage>
  );
}
