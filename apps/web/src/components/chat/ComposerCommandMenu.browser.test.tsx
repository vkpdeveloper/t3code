import { ProviderDriverKind } from "@t3tools/contracts/providerInstance";
import { useRef, useState } from "react";
import { expect, it } from "vite-plus/test";
import { page } from "vite-plus/test/browser";

import "~/index.css";
import { render } from "../../../test/render";
import {
  type ComposerCommandItem,
  ComposerCommandMenu,
  composerSuggestionOptionId,
} from "./ComposerCommandMenu";

const UNAVAILABLE = "Pull requests are not available for this project.";

function Composer({
  items = [],
  activeItemId = null,
}: {
  items?: ComposerCommandItem[];
  activeItemId?: string | null;
}) {
  const composerFormRef = useRef<HTMLFormElement>(null);
  const [open, setOpen] = useState(true);
  return (
    <div>
      <button type="button">Conversation</button>
      <form ref={composerFormRef}>
        <textarea aria-label="Message" defaultValue="#" />
      </form>
      {open && (
        <ComposerCommandMenu
          listId="composer-suggestions"
          composerFormRef={composerFormRef}
          items={items}
          resolvedTheme="light"
          isLoading={false}
          triggerKind="pull-request"
          emptyStateText={UNAVAILABLE}
          activeItemId={activeItemId}
          onHighlightedItemChange={() => {}}
          onSelect={() => {}}
          onDismiss={() => setOpen(false)}
        />
      )}
    </div>
  );
}

it("closes on a click outside the drawer and the composer, and stays open on clicks inside them", async () => {
  await using _ = await render(<Composer />);
  const notice = page.getByText(UNAVAILABLE);

  await notice.click();
  await page.getByRole("textbox", { name: "Message" }).click();
  await expect.element(notice).toBeVisible();

  await page.getByRole("button", { name: "Conversation" }).click();
  await expect.element(notice).not.toBeInTheDocument();
});

it("mounts only the rows near the view of a long list, and always the highlighted one", async () => {
  const items = Array.from({ length: 300 }, (_, index): ComposerCommandItem => {
    const name = `command-${index + 1}`;
    return {
      id: name,
      type: "provider-slash-command",
      provider: ProviderDriverKind.make("codex"),
      command: { name },
      label: name,
      description: "",
    };
  });
  await using screen = await render(<Composer items={items} activeItemId="command-1" />);
  const first = page.getByRole("option", { name: "command-1", exact: true });
  const jumpedTo = page.getByRole("option", { name: "command-150", exact: true });
  await expect.element(first).toBeInViewport();
  expect(screen.getByRole("option").elements().length).toBeLessThan(60);

  await screen.rerender(<Composer items={items} activeItemId="command-150" />);
  await expect.element(jumpedTo).toBeInViewport();
  await expect.element(jumpedTo).toHaveAttribute("aria-posinset", "150");
  await expect.element(jumpedTo).toHaveAttribute("aria-setsize", "300");

  const viewport = jumpedTo.element().closest('[data-slot="scroll-area-viewport"]')!;
  viewport.scrollTop = 0;
  await expect.element(first).toBeInViewport();
  await expect.element(jumpedTo).not.toBeInViewport();
  expect(jumpedTo.element().id).toBe(
    composerSuggestionOptionId("composer-suggestions", "command-150"),
  );
  expect(screen.getByRole("option").elements().length).toBeLessThan(60);
});
