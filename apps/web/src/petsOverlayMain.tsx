import { createRoot } from "react-dom/client";
import "@fontsource-variable/inter";
import "./index.css";
import { DesktopPetsOverlay } from "./components/bots/desktopPets/DesktopPetsOverlay";
import { I18nProvider } from "./i18n/I18nProvider";
import { startI18n, whenLocaleReady } from "./i18n/runtime";
import { refreshTheme } from "./hooks/useTheme";

// The desktop pet window: it draws what the app window sends and holds no connection itself.
const root = document.getElementById("t3-pets-overlay");
const bridge = window.petOverlay;
if (root && bridge) {
  refreshTheme();
  startI18n();
  void whenLocaleReady().then(() =>
    createRoot(root).render(
      <I18nProvider>
        <DesktopPetsOverlay bridge={bridge} />
      </I18nProvider>,
    ),
  );
}
