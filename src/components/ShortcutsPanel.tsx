import { useEffect, useState } from "react";
import { Keyboard, RotateCcw, ShieldAlert, X } from "lucide-react";
import { comboLabel, eventToCombo } from "@/lib/contentMode";
import {
  DEFAULT_SEARCH_HOTKEY,
  searchHotkeyProblem,
  setSearchHotkey,
  useSearchHotkey,
} from "@/lib/searchHotkey";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useAccent } from "@/lib/theme";
import { useT, useTf } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { isTauri } from "@/lib/tauri";
import * as api from "@/api/library";

/** The panic key unless changed (panic_key.rs). */
const DEFAULT_PANIC = "ctrl+alt+l";

/** Settings › Shortcuts: the key combo of the global search. */
export function ShortcutsPanel() {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  const accent = useAccent();
  // iridescent: light frosted cards instead of dark ones (like the Content panel)
  const irid = accent === "iridescent";
  const combo = useSearchHotkey();
  const [recording, setRecording] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // while recording, the next key combo becomes the shortcut
  useEffect(() => {
    if (!recording) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation(); // the search mustn't open while a combo is picked
      if (e.key === "Escape") {
        setRecording(false);
        return;
      }
      const next = eventToCombo(e);
      if (!next) return; // only a modifier so far
      const why = searchHotkeyProblem(next);
      if (why) {
        setProblem(
          why === "sfw"
            ? t("That combo already switches SFW mode.")
            : why === "fullscreen"
              ? t("F11 is for fullscreen.")
              : t("Use Ctrl, Alt or an F key, else it takes a letter away while you type."),
        );
        return; // keep recording
      }
      setSearchHotkey(next);
      setProblem(null);
      setRecording(false);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [recording, t]);

  return (
    <div>
      <div className="flex items-center gap-2">
        <Keyboard className="h-6 w-6 text-brand-300" />
        <h1 className="settings-title text-2xl font-bold tracking-tight text-zinc-50">{t("Shortcuts")}</h1>
      </div>
      <p className="settings-desc mt-1 text-sm text-zinc-400">
        {t("Change the keys that open things. Click the button and press the new combo.")}
      </p>

      <div className="mt-5 space-y-3">
        <PanicRow irid={irid} />
        <div
          className={cn(
            "glass-box flex items-center justify-between gap-3 rounded-xl border border-zinc-800 bg-zinc-900 p-4",
            irid && "glass-box border-white/15 bg-white/10 backdrop-blur-md",
          )}
        >
          <div className="min-w-0">
            <div className="text-sm font-medium text-zinc-100">{t("Global search")}</div>
            <div className={cn("mt-0.5 text-xs", problem && recording ? "text-rose-300" : "text-zinc-500")}>
              {recording
                ? (problem ?? t("Press a key combo… (Esc to cancel)"))
                : t("Finds any creator or reward, from anywhere in MiColl.")}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <button
              type="button"
              onClick={() => {
                setProblem(null);
                setRecording((r) => !r);
              }}
              className={cn(
                "inline-flex min-w-28 items-center justify-center gap-1.5 px-3 py-1.5 text-sm",
                recording ? dlg.controlOn : dlg.control,
              )}
            >
              <Keyboard className="h-4 w-4" />
              {recording ? t("Recording…") : comboLabel(combo)}
            </button>
            {combo !== DEFAULT_SEARCH_HOTKEY && !recording && (
              <button
                type="button"
                onClick={() => setSearchHotkey(DEFAULT_SEARCH_HOTKEY)}
                title={tf("Back to {key}", { key: comboLabel(DEFAULT_SEARCH_HOTKEY) })}
                aria-label={tf("Back to {key}", { key: comboLabel(DEFAULT_SEARCH_HOTKEY) })}
                className={cn("p-1.5", dlg.control)}
              >
                <RotateCcw className="h-4 w-4" />
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

/**
 * The panic key: works anywhere in Windows, also with MiColl in the background. Hides
 * every MiColl window, stops what plays and locks it. Needs Ctrl, Alt or Win (a plain
 * key would be taken from every program). The letter is taken from where it sits on the
 * keyboard (Ctrl+Alt gives other characters on some layouts).
 */
function PanicRow({ irid }: { irid: boolean }) {
  const t = useT();
  const tf = useTf();
  const dlg = useDialogTheme();
  const [state, setState] = useState<api.PanicKey | null>(null);
  const [recording, setRecording] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    if (!isTauri()) return;
    void api.getPanicHotkey().then(setState).catch(() => {});
  }, []);

  const save = (combo: string) => {
    setProblem(null);
    void api
      .setPanicHotkey(combo)
      .then(() => setState({ combo, error: null }))
      .catch((e) => setProblem(t(`${e}`)))
      .finally(() => void api.getPanicHotkey().then(setState).catch(() => {}));
  };

  useEffect(() => {
    if (!recording) return;
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setRecording(false);
        return;
      }
      if (["Control", "Alt", "Shift", "Meta", "AltGraph"].includes(e.key)) return;
      const mods: string[] = [];
      if (e.ctrlKey) mods.push("ctrl");
      if (e.altKey) mods.push("alt");
      if (e.shiftKey) mods.push("shift");
      if (e.metaKey) mods.push("meta");
      // the key where it sits (Ctrl+Alt+Q is "@" on a German keyboard)
      const code = e.code;
      const key = /^Key[A-Z]$/.test(code)
        ? code.slice(3).toLowerCase()
        : /^Digit[0-9]$/.test(code)
          ? code.slice(5)
          : e.key === " "
            ? "space"
            : e.key.toLowerCase();
      if (!mods.some((m) => m === "ctrl" || m === "alt" || m === "meta")) {
        setProblem(t("Use Ctrl, Alt or Win with it, else it takes that key from every other program."));
        return;
      }
      setRecording(false);
      save([...mods, key].join("+"));
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [recording, t]);

  const combo = state?.combo ?? DEFAULT_PANIC;
  const off = state != null && !combo;
  const note = recording
    ? (problem ?? t("Press a key combo… (Esc to cancel)"))
    : (problem ?? (state?.error ? t(state.error) : null));
  return (
    <div
      className={cn(
        "glass-box flex items-center justify-between gap-3 rounded-xl border border-zinc-800 bg-zinc-900 p-4",
        irid && "glass-box border-white/15 bg-white/10 backdrop-blur-md",
      )}
    >
      <div className="min-w-0">
        <div className="flex items-center gap-1.5 text-sm font-medium text-zinc-100">
          <ShieldAlert className="h-4 w-4 shrink-0 text-brand-300" />
          {t("Panic key")}
        </div>
        <div className="mt-0.5 text-xs text-zinc-500">
          {t(
            "Works anywhere in Windows, even when MiColl isn’t in front: hides every MiColl window at once, stops what plays and locks MiColl (with a password set). It comes back from the tray or by starting MiColl again.",
          )}
        </div>
        {note && <div className={cn("mt-1 text-xs", problem || state?.error ? "text-rose-300" : "text-zinc-400")}>{note}</div>}
      </div>
      <div className="flex shrink-0 items-center gap-2">
        <button
          type="button"
          onClick={() => {
            setProblem(null);
            setRecording((r) => !r);
          }}
          className={cn(
            "inline-flex min-w-28 items-center justify-center gap-1.5 px-3 py-1.5 text-sm",
            recording ? dlg.controlOn : dlg.control,
          )}
        >
          <Keyboard className="h-4 w-4" />
          {recording ? t("Recording…") : off ? t("Off") : comboLabel(combo)}
        </button>
        {!off && !recording && (
          <button
            type="button"
            onClick={() => save("")}
            title={t("Turn the panic key off")}
            aria-label={t("Turn the panic key off")}
            className={cn("p-1.5", dlg.control)}
          >
            <X className="h-4 w-4" />
          </button>
        )}
        {combo !== DEFAULT_PANIC && !recording && (
          <button
            type="button"
            onClick={() => save(DEFAULT_PANIC)}
            title={tf("Back to {key}", { key: comboLabel(DEFAULT_PANIC) })}
            aria-label={tf("Back to {key}", { key: comboLabel(DEFAULT_PANIC) })}
            className={cn("p-1.5", dlg.control)}
          >
            <RotateCcw className="h-4 w-4" />
          </button>
        )}
      </div>
    </div>
  );
}
