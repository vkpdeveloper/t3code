import { createFileRoute } from "@tanstack/react-router";

import { DriftSettingsPage } from "../components/settings/DriftSettings";

function SettingsDriftRoute() {
  return <DriftSettingsPage />;
}

export const Route = createFileRoute("/_chat/settings/drift")({
  component: SettingsDriftRoute,
});
