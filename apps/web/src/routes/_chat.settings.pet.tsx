import { createFileRoute } from "@tanstack/react-router";

import { DesktopPetSettingsPage } from "../components/settings/DesktopPetSettings";

function SettingsPetRoute() {
  return <DesktopPetSettingsPage />;
}

export const Route = createFileRoute("/_chat/settings/pet")({
  component: SettingsPetRoute,
});
