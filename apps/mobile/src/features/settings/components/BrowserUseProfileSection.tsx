import {
  type BrowserUseProfileOption,
  type BrowserUseProfileSelection,
  type EnvironmentId,
  sameBrowserUseProfile,
} from "@t3tools/contracts";
import { useGT } from "gt-react-native";

import { ListChoiceRow } from "../../../components/ui/ListChoiceRow";
import { previewEnvironment } from "../../../state/preview";
import { useEnvironmentQuery } from "../../../state/query";
import { SettingsSection } from "./SettingsSection";

const browserUseProfileLabel = (profile: BrowserUseProfileOption) =>
  `${profile.name} (${profile.browserName})`;

/** Profiles are on the machine that runs agents, so this lists one environment's. */
export function BrowserUseProfileSection(props: {
  readonly environmentId: EnvironmentId;
  readonly saved: BrowserUseProfileSelection | null;
  readonly disabled: boolean;
  readonly footer: string | undefined;
  readonly onChange: (profile: BrowserUseProfileSelection | null) => void;
}) {
  const gt = useGT();
  const listed = useEnvironmentQuery(
    previewEnvironment.browserUseProfiles({ environmentId: props.environmentId, input: {} }),
  ).data;
  if (listed === null || listed.profiles.length === 0) return null;
  const savedOption = listed.profiles.find((profile) =>
    sameBrowserUseProfile(profile, props.saved),
  );
  const lastUsed =
    savedOption === undefined
      ? listed.profiles.find((profile) => sameBrowserUseProfile(profile, listed.active))
      : undefined;
  return (
    <SettingsSection title={gt`Browser Use profile`} footer={props.footer}>
      <ListChoiceRow
        label={gt({ context: "browser profile choice" })`Last used`}
        {...(lastUsed === undefined ? {} : { description: browserUseProfileLabel(lastUsed) })}
        selected={savedOption === undefined}
        disabled={props.disabled}
        onPress={() => props.onChange(null)}
      />
      {listed.profiles.map((profile) => (
        <ListChoiceRow
          key={`${profile.browser}:${profile.profile}`}
          label={profile.email ?? profile.name}
          description={profile.email ? browserUseProfileLabel(profile) : profile.browserName}
          selected={profile === savedOption}
          separated
          disabled={props.disabled}
          onPress={() => props.onChange({ browser: profile.browser, profile: profile.profile })}
        />
      ))}
    </SettingsSection>
  );
}
