import { describe, expect, it } from "@effect/vitest";

import { markdownToPlaneHtml, planeAssetIds, planeHtmlToMarkdown } from "./html.ts";

const IMAGE =
  '<image-component src="asset-1" width="640px" height="320px" aspectratio="2" alignment="center" status="uploaded" id="x"></image-component>';

describe("Plane descriptions", () => {
  it("shows an embedded image through its signed URL and writes the asset back on save", () => {
    const html = `<p class="editor-paragraph-block"><span>Before</span></p>${IMAGE}`;
    expect(planeAssetIds(html)).toEqual(["asset-1"]);

    const markdown = planeHtmlToMarkdown(html, new Map([["asset-1", "https://s3.test/a.png?s=1"]]));
    expect(markdown).toContain("![image](https://s3.test/a.png?s=1#plane-asset=asset-1");

    expect(markdownToPlaneHtml(`${markdown}\n\nAfter`)).toBe(
      '<p>Before</p>\n<image-component src="asset-1" width="640px" height="320px" aspectratio="2" alignment="center"></image-component>\n<p>After</p>',
    );
  });

  it("keeps mentions through an edit and leaves code, links and strangers as text", () => {
    const people = [
      { id: "u-1", handle: "sara.k" },
      { id: "u-2", handle: "omar" },
    ];
    const mention = (id: string) =>
      `<mention-component entity_identifier="${id}" entity_name="user_mention"></mention-component>`;
    const markdown = planeHtmlToMarkdown(
      `<p>${mention("u-1")} can you check?</p>`,
      new Map(),
      people,
    );
    expect(markdown).toBe("@sara.k can you check?");

    expect(
      markdownToPlaneHtml(
        `${markdown} Thanks @Omar. Not me@mail.test, \`@omar\` or @nobody. [@omar](https://x.test)`,
        people,
      ),
    ).toBe(
      `<p>${mention("u-1")} can you check? Thanks ${mention("u-2")}. Not <a href="mailto:me@mail.test">me@mail.test</a>, <code>@omar</code> or @nobody. <a href="https://x.test">@omar</a></p>`,
    );
  });

  it("reads the editor's paragraph-wrapped list items as a tight list", () => {
    expect(planeHtmlToMarkdown("<ul><li><p>one</p></li><li><p>two</p></li></ul>")).toBe(
      "- one\n- two",
    );
  });
});
