import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { listen } from "@tauri-apps/api/event";
import { Check, Download, RotateCcw, Square, X, ZoomIn } from "lucide-react";
import { Button } from "@/components/ui/Button";
import { ModelDownloadDialog } from "@/components/ModelDownloadDialog";
import { Progress } from "@/components/WatermarkDialog";
import { useDialogTheme } from "@/lib/dialogTheme";
import { cn } from "@/lib/utils";
import { useT, useTf, useTp } from "@/lib/i18n";
import { isTauri } from "@/lib/tauri";
import { UPSCALE_EVENT, UPSCALE_FACTORS, saveUpscaleFactor, savedUpscaleFactor, type UpscaleTarget } from "@/lib/upscale";
import { useData } from "@/store";
import * as api from "@/api/library";

type Step = "setup" | "running" | "done";

/**
 * "Upscale all pictures" for a whole reward: every picture made 2×, 3× or 4× bigger with
 * the local AI upscaler, from what it shows now (a version without the watermark, say).
 * Each result is a version of its picture (the original stays), Undo switches them back.
 */
export function UpscaleDialog({ rewardId, label, onClose }: { rewardId: number; label: string; onClose: () => void }) {
  const t = useT();
  const tf = useTf();
  const tp = useTp();
  const dlg = useDialogTheme();
  const { refresh } = useData();
  const [step, setStep] = useState<Step>("setup");
  const [factor, setFactorState] = useState(savedUpscaleFactor);
  const setFactor = (n: number) => {
    setFactorState(n);
    saveUpscaleFactor(n);
  };
  const [info, setInfo] = useState<api.UpscaleInfo | null>(null);
  const [model, setModel] = useState<api.AiModelStatus | null>(null);
  const [askModel, setAskModel] = useState(false);
  const [dl, setDl] = useState<{ done: number; total: number } | null>(null);
  const [progress, setProgress] = useState<api.WmProgress | null>(null);
  const [result, setResult] = useState<{ done: number; failed: string[]; stopped: boolean } | null>(null);
  const [undone, setUndone] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const job = useRef(0);
  const ready = !!model?.ready;
  const busy = step === "running";

  useEffect(() => {
    void api.upscaleRewardInfo(rewardId).then(setInfo).catch((e) => setError(`${e}`));
  }, [rewardId]);

  // the upscaler's model, and its download progress
  useEffect(() => {
    if (!isTauri()) return;
    void api.aiModelStatus("esrgan").then(setModel).catch(() => {});
    let alive = true;
    let un: (() => void) | undefined;
    void listen<{ model?: string; done: number; total: number; ready?: boolean }>("ai-model-progress", (e) => {
      if (e.payload.model !== "esrgan") return;
      if (e.payload.ready) {
        setDl(null);
        void api.aiModelStatus("esrgan").then(setModel).catch(() => {});
      } else setDl({ done: e.payload.done, total: e.payload.total });
    }).then((f) => (alive ? (un = f) : f()));
    return () => {
      alive = false;
      un?.();
    };
  }, []);

  // progress of this window's job
  useEffect(() => {
    let alive = true;
    let un: (() => void) | undefined;
    void listen<{ job: number; done: number; total: number }>("upscale-progress", (e) => {
      if (e.payload.job === job.current) setProgress({ ...e.payload, phase: "remove" });
    }).then((f) => (alive ? (un = f) : f()));
    return () => {
      alive = false;
      un?.();
    };
  }, []);

  // closing stops what runs
  const busyRef = useRef(busy);
  busyRef.current = busy;
  useEffect(
    () => () => {
      if (busyRef.current) void api.upscaleStop().catch(() => {});
    },
    [],
  );

  const close = () => {
    if (busy) void api.upscaleStop().catch(() => {});
    onClose();
  };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || askModel) return;
      e.stopPropagation();
      close();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });

  const downloadModel = async () => {
    setDl({ done: 0, total: 0 });
    try {
      await api.aiModelDownload("esrgan");
      setModel(await api.aiModelStatus("esrgan"));
    } catch (e) {
      setError(`${t("Model download failed")} — ${e}`);
    } finally {
      setDl(null);
    }
  };

  const run = async () => {
    setError(null);
    job.current = Math.floor(Math.random() * 1e15) + 1;
    setProgress(null);
    setUndone(false);
    setStep("running");
    try {
      setResult(await api.upscaleReward(rewardId, factor, job.current));
      setStep("done");
      await refresh();
    } catch (e) {
      setStep("setup");
      setError(`${e}`);
    }
  };

  const undo = async () => {
    try {
      await api.upscaleUndo(job.current);
      setUndone(true);
      await refresh();
    } catch (e) {
      setError(`${e}`);
    }
  };

  const n = info?.pictures ?? 0;

  return createPortal(
    <div className="fixed inset-0 z-[125] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm" data-drop-block="">
      <motion.div
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        className={cn("flex max-h-[92vh] w-[34rem] max-w-full flex-col overflow-hidden", dlg.panel)}
      >
        <div className={cn("flex items-center justify-between border-b px-5 py-3.5", dlg.divider)}>
          <div className="min-w-0">
            <h2 className="flex items-center gap-2 text-base font-semibold text-zinc-100">
              <ZoomIn className={cn("h-4 w-4", dlg.accentText)} />
              {t("Upscale all pictures")}
            </h2>
            <p className="truncate text-xs text-zinc-500">{label}</p>
          </div>
          <button onClick={close} className="text-zinc-500 hover:text-zinc-300" title={t("Close (Esc)")}>
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
          {error && <p className={cn("mb-3 px-3 py-2 text-xs text-rose-200", dlg.box)}>{error}</p>}

          {step === "setup" && (
            <div className="space-y-4">
              <p className="text-sm text-zinc-300">
                {t(
                  "Makes every picture of this reward bigger with the local AI upscaler, from what it shows now (a version without the watermark, say). Each result is saved as a version, the originals stay.",
                )}
              </p>
              <div>
                <div className="mb-2 text-[11px] font-semibold uppercase tracking-wide text-zinc-500">{t("How much bigger?")}</div>
                <div className="flex flex-wrap gap-1.5">
                  {UPSCALE_FACTORS.map((f) => (
                    <button
                      key={f}
                      onClick={() => setFactor(f)}
                      className={cn("px-3.5 py-1.5 text-sm font-medium tabular-nums", factor === f ? dlg.controlOn : dlg.control)}
                    >
                      {f}×
                    </button>
                  ))}
                </div>
                <p className="mt-2 text-xs text-zinc-500">
                  {t("Nothing gets longer than 16,000 px. Big pictures and 4× take a while.")}
                </p>
              </div>
              {info && (
                <p className="text-xs text-zinc-400">
                  {tp("{n} pictures", n)}
                  {info.skipped > 0 && ` · ${tf("Left out: {n} (videos, GIFs, other files)", { n: info.skipped })}`}
                </p>
              )}
              {model && !ready && (
                <div className={cn("flex items-center gap-3 px-3 py-2.5", dlg.box)}>
                  <p className="flex-1 text-xs text-zinc-300">
                    {t("The upscaler uses a local AI model (Real-ESRGAN). It’s downloaded once, nothing leaves your PC.")}
                  </p>
                  <Button variant="primary" className={dlg.primary} onClick={() => setAskModel(true)} disabled={!!dl}>
                    <Download className="h-4 w-4" />
                    {dl
                      ? dl.total > 0
                        ? tf("Downloading… {pct}%", { pct: Math.round((dl.done / dl.total) * 100) })
                        : t("Downloading…")
                      : t("Get AI upscaler (~5 MB)")}
                  </Button>
                </div>
              )}
            </div>
          )}

          {step === "running" && <Progress p={progress} label={tf("Upscaling {factor}×…", { factor })} />}

          {step === "done" && result && (
            <div className="space-y-3 py-4 text-center">
              <Check className={cn("mx-auto h-8 w-8", dlg.accentText)} />
              <p className="text-sm text-zinc-200">
                {undone
                  ? t("Undone — the pictures show what they showed before.")
                  : tf("Upscaled: {pictures}. Each is a version, the originals stay.", { pictures: tp("{n} pictures", result.done) })}
              </p>
              {result.stopped && !undone && <p className="text-xs text-zinc-400">{t("Stopped — the rest stays as it was.")}</p>}
              {result.failed.length > 0 && (
                <p className={cn("whitespace-pre-line px-3 py-2 text-left text-xs text-rose-200", dlg.box)}>
                  {result.failed.join("\n")}
                </p>
              )}
            </div>
          )}
        </div>

        <div className={cn("flex items-center justify-end gap-2 border-t px-5 py-3", dlg.divider)}>
          {step === "setup" && (
            <>
              <Button variant="ghost" onClick={close}>
                {t("Close")}
              </Button>
              <Button variant="primary" className={dlg.primary} onClick={() => void run()} disabled={!ready || n === 0}>
                <ZoomIn className="h-4 w-4" />
                {tf("Upscale {pictures}", { pictures: tp("{n} pictures", n) })}
              </Button>
            </>
          )}
          {busy && (
            <Button variant="ghost" onClick={() => void api.upscaleStop()}>
              <Square className="h-4 w-4" />
              {t("Stop")}
            </Button>
          )}
          {step === "done" && (
            <>
              {!undone && result && result.done > 0 && (
                <Button variant="ghost" onClick={() => void undo()}>
                  <RotateCcw className="h-4 w-4" />
                  {t("Undo")}
                </Button>
              )}
              <Button variant="primary" className={dlg.primary} onClick={close}>
                {t("Close")}
              </Button>
            </>
          )}
        </div>
      </motion.div>

      {askModel && (
        <ModelDownloadDialog
          model="esrgan"
          info={model ?? undefined}
          onConfirm={() => {
            setAskModel(false);
            void downloadModel();
          }}
          onCancel={() => setAskModel(false)}
        />
      )}
    </div>,
    document.body,
  );
}

/** Listens for openUpscale() and shows the window (mounted once per window). */
export function UpscaleHost() {
  const [target, setTarget] = useState<UpscaleTarget | null>(null);
  useEffect(() => {
    const on = (e: Event) => {
      const d = (e as CustomEvent<UpscaleTarget>).detail;
      if (d?.rewardId != null) setTarget(d);
    };
    window.addEventListener(UPSCALE_EVENT, on);
    return () => window.removeEventListener(UPSCALE_EVENT, on);
  }, []);
  if (!target) return null;
  return <UpscaleDialog rewardId={target.rewardId} label={target.label} onClose={() => setTarget(null)} />;
}
