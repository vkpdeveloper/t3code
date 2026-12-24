import { describe, expect, it } from "vite-plus/test";

import { orderDiffFilesForReview, rowsWithFileNameFirst } from "./diffFileOrder.ts";

const order = (paths: ReadonlyArray<string>) => orderDiffFilesForReview(paths, (path) => path);

describe("orderDiffFilesForReview", () => {
  it("places source before tests and generated files across path conventions", () => {
    const source = ["src/app.ts", "src/dist.ts", "src/testing.ts"];
    const tests = [
      "src/__tests__/app.ts",
      "src/app_test.go",
      "src/app.spec.tsx",
      "src/app.test.ts",
      "src/test_app.py",
      "test/app.ts",
      "tests/helpers/app.ts",
    ];
    const generated = [
      "apps/web/package-lock.json",
      "dist/app.js",
      "packages/core/vendor/lib.js",
      "pnpm-lock.yaml",
      "public/app.min.js",
      "src/__snapshots__/app.ts",
      "src/api.generated.ts",
      "src/app.test.ts.snap",
    ];
    expect(order([...generated, ...tests, ...source].toReversed())).toEqual([
      ...source,
      ...tests.slice(0, 5),
      // Generated files under src/ stay in src/ so the list matches the tree.
      "src/__snapshots__/app.ts",
      "src/api.generated.ts",
      "src/app.test.ts.snap",
      ...tests.slice(5),
      ...generated.slice(0, 5),
    ]);
  });

  it("pulls a test listed last into its directory", () => {
    expect(
      order([
        "server/device/Host.ts",
        "web/settings.ts",
        "server/ws.ts",
        "server/device/Host.test.ts",
        "web/settings.test.ts",
      ]),
    ).toEqual([
      "server/device/Host.ts",
      "server/device/Host.test.ts",
      "server/ws.ts",
      "web/settings.ts",
      "web/settings.test.ts",
    ]);
  });
});

describe("rowsWithFileNameFirst", () => {
  it("starts headers with the file name and leaves other rows alone", () => {
    const line = { kind: "line", filePath: "src/app.ts" };
    const headers = rowsWithFileNameFirst([
      { kind: "file", filePath: "README.md" },
      { kind: "file", filePath: "src/lib/app.ts", previousPath: "src/lib/app.ts" },
      { kind: "file", filePath: "src/lib/app.ts", previousPath: "src/main.ts" },
      line,
    ]);
    expect(headers.map((row) => row.filePath)).toEqual([
      "README.md",
      "app.ts · src/lib",
      "app.ts · src/lib ← src/main.ts",
      "src/app.ts",
    ]);
    // The native view adds its own "old -> new" when a previous path is left in.
    expect(headers[2]).toMatchObject({ previousPath: null });
  });
});
