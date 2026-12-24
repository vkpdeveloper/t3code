import { useAtomValue } from "@effect/atom-react";
import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { BotSkill } from "@t3tools/contracts/bot";
import { msg, part, plural } from "gt-i18n";
import { type StackNavigationProp, useNavigation, useRoute } from "nitro-ui-navigation";

import { useMessages } from "../../i18n/messages.ts";
import type { BotRouteParams, DetailRoutes } from "../../routes.ts";
import type { EnvironmentBot } from "../../state/bots.ts";
import { useEnvironmentQuery } from "../../state/query.ts";
import { appAtomRegistry } from "../../state/registry.ts";
import { serverEnvironment } from "../../state/server.ts";
import { GroupedRow, GroupedSection } from "../../ui/Grouped.tsx";
import { SwipeActions } from "../../ui/SwipeActions.tsx";
import { useTheme } from "../../ui/theme.ts";
import { rem } from "../../ui/typography.ts";
import { confirm, impactHaptic } from "../../ui/uikit.ts";
import { ListMessage } from "../forge/ForgeUI.tsx";
import { alertBotFailure } from "./botFailureAlert.ts";
import { BotLoadState } from "./BotLoadState.tsx";
import { BotPage } from "./BotPage.tsx";
import { BotProfilePageList } from "./BotProfilePageList.tsx";

export function BotSkillsScreen() {
  const m = useMessages();
  return (
    <BotPage params={useRoute().params as BotRouteParams} title={() => m(msg("Skills"))} scrolls>
      {(entry) => <BotSkillsBody entry={entry} />}
    </BotPage>
  );
}

function BotSkillsBody(props: { readonly entry: EnvironmentBot }) {
  const { entry } = props;
  const m = useMessages();
  const navigation = useNavigation<StackNavigationProp<DetailRoutes>>();
  const skillsAtom = serverEnvironment.botSkills({
    environmentId: entry.environmentId,
    input: { botId: entry.bot.id },
  });
  const skills = useEnvironmentQuery(skillsAtom);
  const canDelete = useAtomValue(
    serverEnvironment.deleteBotSkill.permissionAtom(entry.environmentId),
  );

  const remove = async (skill: BotSkill) => {
    impactHaptic();
    const confirmed = await confirm({
      title: m(msg`Delete the skill "${{ name: skill.name }}"? Its saved data stays.`),
      message: "",
      confirmText: m(msg("Delete")),
      destructive: true,
    });
    if (!confirmed) return false;
    const result = await runAtomCommand(appAtomRegistry, serverEnvironment.deleteBotSkill, {
      environmentId: entry.environmentId,
      input: { botId: entry.bot.id, name: skill.name },
    });
    if (result._tag === "Success") skills.refresh();
    else alertBotFailure(m(msg("Could not delete the skill")), result, m);
    return result._tag === "Success";
  };

  const list = skills.data?.skills ?? [];
  return (
    <BotProfilePageList query={skillsAtom} gap={rem(0.75)}>
      {skills.error !== null || skills.data === null ? (
        <BotLoadState key="load" query={skills} />
      ) : null}
      {skills.data !== null && list.length === 0 ? (
        <ListMessage
          key="empty"
          icon="cube"
          title={m(msg("No skills yet"))}
          detail={m(msg("Ask the bot to build one, or to install one from skills.sh."))}
        />
      ) : null}
      {list.length > 0 ? (
        <GroupedSection
          key="skills"
          {...(canDelete ? { footer: m(msg("Swipe a skill left to delete it.")) } : {})}
        >
          {list.map((skill) => (
            <SkillRow
              key={skill.name}
              skill={skill}
              canDelete={canDelete}
              onOpen={() =>
                navigation.push("ThreadFile", {
                  environmentId: entry.environmentId,
                  threadId: entry.bot.threadId,
                  path: skill.path,
                })
              }
              onDelete={() => remove(skill)}
            />
          ))}
        </GroupedSection>
      ) : null}
    </BotProfilePageList>
  );
}

function SkillRow(props: {
  readonly skill: BotSkill;
  readonly canDelete: boolean;
  readonly onOpen: () => void;
  readonly onDelete: () => Promise<boolean>;
}) {
  const { skill } = props;
  const m = useMessages();
  const theme = useTheme();
  const row = (
    <GroupedRow
      icon="cube"
      title={skill.name}
      {...(skill.description === "" ? {} : { subtitle: skill.description })}
      detail={m(
        msg`${plural(
          { count: skill.uses },
          {
            one: part`${{ count: skill.uses }} use`,
            other: part`${{ count: skill.uses }} uses`,
          },
        )}`,
      )}
      onPress={props.onOpen}
    />
  );
  if (!props.canDelete) return row;
  const deleteLabel = m(msg("Delete"));
  return (
    <SwipeActions
      actions={[
        {
          id: "delete",
          title: deleteLabel,
          accessibilityLabel: deleteLabel,
          systemImage: "trash",
          tone: "danger",
        },
      ]}
      resetKey={skill.name}
      background={theme.groupedCard}
      onAction={props.onDelete}
    >
      {row}
    </SwipeActions>
  );
}
