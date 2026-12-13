import { useState } from "react";
import { expect, it } from "vite-plus/test";
import { page, userEvent } from "vite-plus/test/browser";

import { render } from "../../../test/render";
import {
  ComposerPlacePicker,
  type PlaceColumnId,
  type PlaceRowData,
  PlaceRows,
  usePlacePicker,
} from "./ComposerPlace";

function Picker() {
  const picker = usePlacePicker();
  const [picked, setPicked] = useState("none");
  const { state } = picker;
  const rows = (labels: readonly string[], selected: string): PlaceRowData[] =>
    labels.map((label) => ({
      key: label,
      label,
      selected: label === selected,
      onPick: () => {
        setPicked(label);
        picker.close();
      },
    }));
  const column = (id: PlaceColumnId, label: string, labels: readonly string[], chosen: string) => ({
    id,
    label,
    shortcutLabel: null,
    content: (
      <PlaceRows
        rows={rows(labels, chosen)}
        query={state.column === id ? state.query : ""}
        active={state.column === id ? state.index : undefined}
      />
    ),
  });
  return (
    <>
      <ComposerPlacePicker
        picker={picker}
        label="Where the thread runs"
        columns={[
          column("project", "Project", ["acme-app", "api", "web"], "acme-app"),
          column("branch", "Branch", ["New worktree", "main", "feat/dark-mode"], "main"),
          column("machine", "Machine", ["Mac mini", "Dell"], "Mac mini"),
        ]}
      >
        acme-app
      </ComposerPlacePicker>
      <button type="button" onClick={() => picker.openAt("machine")}>
        Open machine
      </button>
      <p role="status">{picked}</p>
    </>
  );
}

const activeRow = () => page.getByRole("dialog").element().querySelector("[data-active]");
const pickerHasFocus = () =>
  expect.poll(() => document.activeElement?.hasAttribute("data-composer-place-picker")).toBe(true);

it("moves across columns with arrows, filters by typing, and picks with Enter", async () => {
  await using screen = await render(<Picker />, { router: false }); // no routes involved
  await userEvent.click(screen.getByRole("button", { name: "Where the thread runs" }));
  await pickerHasFocus();
  // Each column starts on its chosen row.
  expect(activeRow()?.textContent).toContain("acme-app");
  await userEvent.keyboard("{ArrowRight}");
  expect(activeRow()?.textContent).toContain("main");
  await userEvent.keyboard("{ArrowDown}");
  expect(activeRow()?.textContent).toContain("feat/dark-mode");

  await userEvent.keyboard("{ArrowLeft}we");
  await expect.element(page.getByRole("option", { name: "api" })).not.toBeInTheDocument();
  await userEvent.keyboard("{Enter}");
  await expect.element(screen.getByRole("status")).toHaveTextContent("web");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
});

it("opens on the column its key asks for", async () => {
  await using screen = await render(<Picker />, { router: false }); // no routes involved
  await userEvent.click(screen.getByRole("button", { name: "Open machine" }));
  await pickerHasFocus();
  await userEvent.keyboard("{ArrowDown}{Enter}");
  await expect.element(screen.getByRole("status")).toHaveTextContent("Dell");
});
