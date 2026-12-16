import { createRoot } from "react-dom/client";
import "@fontsource-variable/inter";
import "./driftOverlay.css";
import { DriftOverlay } from "./components/drift/DriftOverlay";
import { DriftScreenView } from "./components/drift/DriftScreenView";
import { I18nProvider } from "./i18n/I18nProvider";
import { startI18n, whenLocaleReady } from "./i18n/runtime";

// Drift's pill, or with #screen what Drift shows across the screen. Each draws what the desktop
// sends and holds no connection itself.
const root = document.getElementById("t3-drift-overlay");
const bridge = window.driftOverlay;
if (root && bridge) {
  startI18n();
  void whenLocaleReady().then(() =>
    createRoot(root).render(
      <I18nProvider>
        {window.location.hash === "#screen" ? (
          <DriftScreenView bridge={bridge} />
        ) : (
          <DriftOverlay bridge={bridge} />
        )}
      </I18nProvider>,
    ),
  );
}
