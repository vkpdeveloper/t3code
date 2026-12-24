import type { BotSkill } from "@t3tools/contracts/bot";
import { parse as parseYaml } from "yaml";

import { quoteColonPlainScalars } from "../provider/Drivers/skillFrontmatter.ts";

const FRONTMATTER = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/u;
const DESCRIPTION_MAX_CHARS = 200;
// Sent with every turn, so the list stays short; the bot can read its folder for the rest.
const SKILLS_TEXT_MAX_CHARS = 2_000;

/** The `description` in a SKILL.md's frontmatter, on one line; empty when it has none. */
export function botSkillDescription(contents: string): string {
  const frontmatter = FRONTMATTER.exec(contents)?.[1];
  if (frontmatter === undefined) return "";
  // Agents accept `key: a: b` scalars that YAML rejects; retry with them quoted.
  for (const text of [frontmatter, quoteColonPlainScalars(frontmatter)]) {
    let parsed: unknown;
    try {
      parsed = parseYaml(text);
    } catch {
      continue;
    }
    if (typeof parsed !== "object" || parsed === null || !("description" in parsed)) return "";
    return typeof parsed.description === "string"
      ? parsed.description.replaceAll(/\s+/gu, " ").trim()
      : "";
  }
  return "";
}

/** The skills as they stand now; empty for none, so the persona's guidance stands alone. */
export function buildBotSkills(skills: ReadonlyArray<Pick<BotSkill, "name" | "description">>) {
  if (skills.length === 0) return "";
  const lines: Array<string> = [];
  let length = 0;
  for (const skill of skills) {
    const description =
      skill.description.length > DESCRIPTION_MAX_CHARS
        ? `${skill.description.slice(0, DESCRIPTION_MAX_CHARS - 1)}…`
        : skill.description;
    const line = description === "" ? `- ${skill.name}` : `- ${skill.name}: ${description}`;
    if (length + line.length > SKILLS_TEXT_MAX_CHARS) break;
    lines.push(line);
    length += line.length + 1;
  }
  const omitted = skills.length - lines.length;
  return [
    "<bot_skills>",
    "Your skills when this session last loaded them; open one with `bot_skill_use`.",
    ...lines,
    ...(omitted > 0 ? [`- ${omitted} more in your skills folder.`] : []),
    "</bot_skills>",
  ].join("\n");
}
