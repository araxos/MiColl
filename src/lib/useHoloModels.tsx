/**
 * The two models of the holo: the subject's outline ("isnet", nothing works without it) and
 * the depth (an extra). Asks before a download, one dialog for all who need them.
 */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { listen } from "@tauri-apps/api/event";
import { useActions } from "@/actions";
import { aiModelDownload, aiModelStatus, type AiModelStatus } from "@/api/library";
import { ModelDownloadDialog } from "@/components/ModelDownloadDialog";
import { stillsRetry } from "@/lib/holoStill";
import { useT } from "@/lib/i18n";

type Id = "isnet" | "depth";

/** The depth model wasn't wanted (it's only offered once by itself). */
const DEPTH_KEY = "micoll.holoDepth";
// known from the last look, so the next viewer starts right away
let hasDepth = false;

export function useHoloModels(): {
  /** Make sure the outline model is there. False = not wanted or it failed. */
  ensure: () => Promise<boolean>;
  /** Look for the depth model and offer it (once, `ask` = in any case). */
  offerDepth: (ask?: boolean) => Promise<void>;
  /** The depth model is there. */
  depth: boolean;
  /** Percent of a running download. */
  loading: number | null;
  dialog: ReactNode;
} {
  const t = useT();
  const { showToast } = useActions();
  const [depth, setDepth] = useState(hasDepth);
  const [loading, setLoading] = useState<number | null>(null);
  const [asked, setAsked] = useState<{ id: Id; info: AiModelStatus; answer: (yes: boolean) => void } | null>(null);
  // closed while it asks: that's a no
  const open = useRef(asked);
  open.current = asked;
  useEffect(() => () => open.current?.answer(false), []);

  const ask = async (id: Id, info: AiModelStatus) => {
    const yes = await new Promise<boolean>((answer) => setAsked({ id, info, answer }));
    setAsked(null);
    if (!yes) return false;
    setLoading(0);
    const off = await listen<{ model?: string; done: number; total: number }>("ai-model-progress", (e) => {
      const { model, done, total } = e.payload;
      if (model === id && total > 0) setLoading(Math.round((done / total) * 100));
    }).catch(() => null);
    try {
      await aiModelDownload(id);
      stillsRetry();
      return true;
    } catch (e) {
      showToast({ tone: "error", title: t("Model download failed"), problem: String(e) });
      return false;
    } finally {
      off?.();
      setLoading(null);
    }
  };
  const ensure = async () => {
    const info = await aiModelStatus("isnet");
    return info.ready || (await ask("isnet", info));
  };
  const offerDepth = async (force = false) => {
    const info = await aiModelStatus("depth");
    let ready = info.ready;
    if (!ready && (force || localStorage.getItem(DEPTH_KEY) !== "no")) {
      ready = await ask("depth", info);
      if (!ready) localStorage.setItem(DEPTH_KEY, "no");
    }
    hasDepth = ready;
    setDepth(ready);
  };

  return {
    ensure,
    offerDepth,
    depth,
    loading,
    dialog: asked && (
      <ModelDownloadDialog
        model={asked.id}
        info={asked.info}
        onConfirm={() => asked.answer(true)}
        onCancel={() => asked.answer(false)}
      />
    ),
  };
}
