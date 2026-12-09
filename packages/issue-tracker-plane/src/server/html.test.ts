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

  it("reads the editor's paragraph-wrapped list items as a tight list", () => {
    expect(planeHtmlToMarkdown("<ul><li><p>one</p></li><li><p>two</p></li></ul>")).toBe(
      "- one\n- two",
    );
  });
});
