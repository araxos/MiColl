import { useState } from "react";
import { createPortal } from "react-dom";
import { motion } from "framer-motion";
import { ChevronDown, ImagePlus, Loader2, X } from "lucide-react";
import { Button } from "@/components/ui/Button";
import type { BulkVersionPlan } from "@/api/library";
import { useDialogTheme } from "@/lib/dialogTheme";
import { useT, useTf } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/**
 * "Add bulk versions": what the picked folder holds for the reward's pictures (matched by
 * name), then add them all in one go. The counts first, the names behind a fold.
 */
export function BulkVersionsDialog({
  title,
  folder,
  plan,
  busy,
  onAdd,
  onClose,
}: {
  /** The reward's name. */
  title: string;
  folder: string;
  plan: BulkVersionPlan;
  busy: boolean;
  onAdd: () => void;
  onClose: () => void;
}) {
  const t = useT();
  const tf = useTf();
  const { panel, primary, box } = useDialogTheme();
  const found = plan.matches.length;
  const files = plan.matches.reduce((n, m) => n + m.files.length, 0);
  const total = found + plan.missing.length;
  return createPortal(
    <div data-drop-block="" className="fixed inset-0 z-[60] flex items-center justify-center bg-black/60 p-4 backdrop-blur-sm">
      <motion.div
        initial={{ opacity: 0, y: 12, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        className={cn("flex max-h-[80vh] w-[28rem] flex-col p-5", panel)}
      >
        <div className="mb-1 flex items-center justify-between">
          <h2 className="text-base font-semibold text-zinc-100">{t("Add bulk versions")}</h2>
          <button onClick={onClose} disabled={busy} className="text-zinc-500 hover:text-zinc-300">
            <X className="h-4 w-4" />
          </button>
        </div>
        <p className="truncate text-xs text-zinc-500" title={folder}>
          {title} · {folder.split(/[\\/]/).pop()}
        </p>
        <div className={cn("mt-4 grid grid-cols-2 gap-2 p-3", box)}>
          <div>
            <div className="text-2xl font-semibold tabular-nums text-emerald-300">{found}</div>
            <div className="text-xs text-zinc-400">{tf("of {n} pictures found", { n: total })}</div>
          </div>
          <div>
            <div className="text-2xl font-semibold tabular-nums text-zinc-300">{plan.missing.length}</div>
            <div className="text-xs text-zinc-400">{t("not found")}</div>
          </div>
        </div>
        <div className="mt-3 min-h-0 space-y-1 overflow-y-auto pr-1 text-xs">
          {found > 0 && (
            <Fold label={tf("Found ({n})", { n: found })}>
              {plan.matches.map((m) => (
                <li key={m.origPath} className="truncate" title={m.files.join("\n")}>
                  <span className="text-zinc-200">{m.origName}</span>
                  <span className="text-zinc-500"> ← {m.files.map((f) => f.split(/[\\/]/).pop()).join(", ")}</span>
                </li>
              ))}
            </Fold>
          )}
          {plan.missing.length > 0 && (
            <Fold label={tf("Not found ({n})", { n: plan.missing.length })}>
              {plan.missing.map((n, i) => (
                <li key={i} className="truncate text-zinc-400">
                  {n}
                </li>
              ))}
            </Fold>
          )}
          {plan.unused.length > 0 && (
            <Fold label={tf("Fit no picture ({n})", { n: plan.unused.length })}>
              {plan.unused.map((n, i) => (
                <li key={i} className="truncate text-zinc-400">
                  {n}
                </li>
              ))}
            </Fold>
          )}
          {plan.unclear.length > 0 && (
            <Fold label={tf("Fit two pictures of the same name, left out ({n})", { n: plan.unclear.length })}>
              {plan.unclear.map((n, i) => (
                <li key={i} className="truncate text-zinc-400">
                  {n}
                </li>
              ))}
            </Fold>
          )}
        </div>
        <p className="mt-3 text-xs text-zinc-500">
          {found > 0
            ? t("A file belongs to the picture whose name is in its own name. The new versions are shown, the originals stay.")
            : t("No file in this folder has the name of one of the reward’s pictures in it.")}
        </p>
        <div className="mt-4 flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button variant="primary" disabled={!found || busy} onClick={onAdd} className={primary}>
            {busy ? <Loader2 className="h-4 w-4 animate-spin" /> : <ImagePlus className="h-4 w-4" />}
            {tf("Add the versions ({n})", { n: files })}
          </Button>
        </div>
      </motion.div>
    </div>,
    document.body,
  );
}

/** A folded list of names. */
function Fold({ label, children }: { label: string; children: React.ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="flex w-full items-center gap-1.5 py-1 text-left text-zinc-300 hover:text-zinc-100"
      >
        <ChevronDown className={cn("h-3.5 w-3.5 shrink-0 transition-transform", !open && "-rotate-90")} />
        {label}
      </button>
      {open && <ul className="ml-5 space-y-0.5 pb-1">{children}</ul>}
    </div>
  );
}
