/**
 * Plane stores its editor's HTML; T3 edits Markdown. An `<image-component>` reads as an image whose
 * `#plane-asset=` fragment carries the asset back on a write, and a text-less `<mention-component>`
 * reads as `@display_name` (unique per workspace), which writes back as one for a member.
 */

import type { Element, ElementContent, Root, RootContent, Text } from "hast";
import rehypeParse from "rehype-parse";
import rehypeRemark from "rehype-remark";
import rehypeStringify from "rehype-stringify";
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import remarkRehype from "remark-rehype";
import remarkStringify from "remark-stringify";
import { unified } from "unified";

const ASSET_FRAGMENT = "plane-asset";
/** Layout Plane's editor keeps on an image, carried through Markdown so a save keeps it. */
const IMAGE_LAYOUT = ["width", "height", "aspectratio", "alignment"] as const;

type Node = Root | RootContent;

function walk(node: Node, visit: (element: Element) => void) {
  if (node.type === "element") visit(node);
  if ("children" in node) for (const child of node.children) walk(child, visit);
}

const isImageComponent = (element: Element) => element.tagName === "image-component";
const isMention = (element: Element) =>
  element.tagName === "mention-component" && attribute(element, "entity_name") === "user_mention";

/** A workspace member a body can mention, by the display name Plane shows after the `@`. */
export interface PlaneMentionable {
  readonly id: string;
  readonly handle: string;
}

const attribute = (element: Element, name: string) => {
  const value = element.properties[name];
  return typeof value === "string" || typeof value === "number" ? String(value) : undefined;
};

const parseHtml = (html: string) => unified().use(rehypeParse, { fragment: true }).parse(html);

/** The assets a Plane HTML body embeds, which need signed URLs before it can be shown. */
export function planeAssetIds(html: string): string[] {
  const ids = new Set<string>();
  walk(parseHtml(html), (element) => {
    const id = isImageComponent(element) ? attribute(element, "src") : undefined;
    if (id !== undefined && id.length > 0) ids.add(id);
  });
  return [...ids];
}

/**
 * `signedUrls` maps an asset id to a URL that shows it; an asset missing from it keeps a
 * link-less image. A mention of someone missing from `people` reads as `@someone`.
 */
export function planeHtmlToMarkdown(
  html: string,
  signedUrls: ReadonlyMap<string, string> = new Map(),
  people: ReadonlyArray<PlaneMentionable> = [],
): string {
  const tree = parseHtml(html);
  const handles = new Map(people.map((person) => [person.id, person.handle]));
  walk(tree, (element) => {
    if (isMention(element)) {
      const handle = handles.get(attribute(element, "entity_identifier") ?? "") ?? "someone";
      // A span rather than bare text, so the walk can rewrite it in place.
      element.tagName = "span";
      element.properties = {};
      element.children = [{ type: "text", value: `@${handle}` }];
      return;
    }
    // Plane wraps every list item's text in a paragraph, which Markdown reads as a loose list.
    const [paragraph, ...rest] = element.children;
    if (element.tagName === "li" && rest.length === 0 && paragraph?.type === "element") {
      if (paragraph.tagName === "p") element.children = paragraph.children;
    }
    if (!isImageComponent(element)) return;
    const id = attribute(element, "src") ?? "";
    const fragment = new URLSearchParams({ [ASSET_FRAGMENT]: id });
    for (const name of IMAGE_LAYOUT) {
      const value = attribute(element, name);
      if (value !== undefined) fragment.set(name, value);
    }
    element.tagName = "img";
    element.properties = {
      src: `${signedUrls.get(id) ?? ""}#${fragment.toString()}`,
      alt: "image",
    };
    element.children = [];
  });
  const processor = unified()
    .use(rehypeRemark)
    .use(remarkGfm)
    .use(remarkStringify, { bullet: "-", emphasis: "_", rule: "-" });
  return processor.stringify(processor.runSync(tree)).trim();
}

function toImageComponent(element: Element): Element | null {
  if (element.tagName !== "img") return null;
  const src = attribute(element, "src") ?? "";
  const hash = src.indexOf("#");
  if (hash === -1) return null;
  const fragment = new URLSearchParams(src.slice(hash + 1));
  const id = fragment.get(ASSET_FRAGMENT);
  if (id === null || id.length === 0) return null;
  const properties: Element["properties"] = { src: id };
  for (const name of IMAGE_LAYOUT) {
    const value = fragment.get(name);
    if (value !== null) properties[name] = value;
  }
  return { type: "element", tagName: "image-component", properties, children: [] };
}

/** Plane's editor places an image as a block of its own, never inside a paragraph. */
function restoreImages(children: Array<ElementContent | RootContent>) {
  for (const [index, child] of children.entries()) {
    if (child.type !== "element") continue;
    const meaningful = child.children.filter(
      (node) => !(node.type === "text" && node.value.trim() === ""),
    );
    const only = meaningful.length === 1 ? meaningful[0] : undefined;
    const lone = child.tagName === "p" && only?.type === "element" ? toImageComponent(only) : null;
    if (lone !== null) {
      children[index] = lone;
      continue;
    }
    const image = toImageComponent(child);
    if (image !== null) {
      children[index] = image;
      continue;
    }
    restoreImages(child.children);
  }
}

// A handle ends on a word character, so a sentence's closing period stays text.
const MENTION = /(^|[^\w@.])@([\w.-]*\w)/gu;

function mentionComponent(id: string): Element {
  return {
    type: "element",
    tagName: "mention-component",
    properties: { entity_identifier: id, entity_name: "user_mention" },
    children: [],
  };
}

/** Splits `@handle` out of prose into mention components, never inside code or a link. */
function restoreMentions(parent: Root | Element, ids: ReadonlyMap<string, string>) {
  if (parent.type === "element" && ["code", "pre", "a"].includes(parent.tagName)) return;
  parent.children = parent.children.flatMap((child): Array<ElementContent | RootContent> => {
    if (child.type === "element") {
      restoreMentions(child, ids);
      return [child];
    }
    if (child.type !== "text") return [child];
    const parts: Array<Text | Element> = [];
    let last = 0;
    for (const match of child.value.matchAll(MENTION)) {
      const id = ids.get(match[2]!.toLowerCase());
      if (id === undefined) continue;
      const start = match.index + match[1]!.length;
      if (start > last) parts.push({ type: "text", value: child.value.slice(last, start) });
      parts.push(mentionComponent(id));
      last = match.index + match[0].length;
    }
    if (parts.length === 0) return [child];
    if (last < child.value.length) parts.push({ type: "text", value: child.value.slice(last) });
    return parts;
  }) as typeof parent.children;
}

export function markdownToPlaneHtml(
  markdown: string,
  people: ReadonlyArray<PlaneMentionable> = [],
): string {
  if (markdown.trim().length === 0) return "<p></p>";
  const processor = unified().use(remarkParse).use(remarkGfm).use(remarkRehype);
  const tree = processor.runSync(processor.parse(markdown)) as Root;
  restoreImages(tree.children);
  if (people.length > 0) {
    restoreMentions(
      tree,
      new Map(people.map((person) => [person.handle.toLowerCase(), person.id])),
    );
  }
  return unified().use(rehypeStringify).stringify(tree);
}
