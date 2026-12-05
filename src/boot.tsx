/** The actual app. main.tsx loads this after the splash is visible. */
import React from "react";
import ReactDOM from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import App from "./App";
import { DataProvider } from "@/store";
import { ActionsProvider } from "@/actions";
import { PopoutViewer } from "@/components/PopoutViewer";
import { VideoPip } from "@/components/VideoPip";
import { TemplateEditorWindow } from "@/components/TemplateEditor";
import "./index.css";
// fonts for the premium themes (Orbitron = cyberpunk, Zen Maru Gothic = sakura,
// Exo 2 = base font). Only latin subsets to keep the bundle small.
import "@fontsource/orbitron/500.css";
import "@fontsource/orbitron/700.css";
import "@fontsource/zen-maru-gothic/latin-400.css";
import "@fontsource/zen-maru-gothic/latin-500.css";
import "@fontsource/zen-maru-gothic/latin-700.css";
// Kaisei Decol: sakura's display font for template creator cards (latin, bold only)
import "@fontsource/kaisei-decol/latin-700.css";
// Pyre: Sora for the app, Playfair Display for its glowing titles
import "@fontsource/sora/latin-400.css";
import "@fontsource/sora/latin-500.css";
import "@fontsource/sora/latin-600.css";
import "@fontsource/sora/latin-700.css";
import "@fontsource/playfair-display/latin-700.css";
// and Italiana for the names on its card frame
import "@fontsource/italiana/latin-400.css";
import "@fontsource/exo-2/400.css";
import "@fontsource/exo-2/500.css";
import "@fontsource/exo-2/600.css";
import "@fontsource/exo-2/700.css";
// Unbounded (iridescent) is loaded in index.css, one weight lighter
import { applyAccent, getAccent } from "@/lib/theme";
import { applyGlassButtons } from "@/lib/glassButtons";
import { applyTemplateFont } from "@/lib/templateFont";
import { applyDocumentLang } from "@/lib/i18n";
import { initAppLog } from "@/lib/applog";

// the error log (only writes when turned on in Settings → Feedback)
void initAppLog();

// apply the saved accent before the first paint (no color flash)
applyAccent(getAccent());
// same for the frosted buttons flag
applyGlassButtons();
// same for the template font
applyTemplateFont();
// set <html lang> early too (screen readers, spell check)
applyDocumentLang();

// pop-out window (?popout=<id>) only shows the viewer, no app chrome and no lock logic
const popoutId = new URLSearchParams(window.location.search).get("popout");
// picture in picture (?pip=<id>): only a video and its controls
const pipId = new URLSearchParams(window.location.search).get("pip");
// the template editor in its own window (?template=<id>)
const templateId = new URLSearchParams(window.location.search).get("template");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <BrowserRouter>
      {pipId ? (
        <VideoPip id={pipId} />
      ) : templateId ? (
        <DataProvider>
          <ActionsProvider>
            <TemplateEditorWindow id={templateId} />
          </ActionsProvider>
        </DataProvider>
      ) : popoutId ? (
        <DataProvider>
          <ActionsProvider>
            <PopoutViewer id={popoutId} />
          </ActionsProvider>
        </DataProvider>
      ) : (
        <App />
      )}
    </BrowserRouter>
  </React.StrictMode>,
);
