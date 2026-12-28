import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, Users } from "lucide-react";
import { cardsSetTypes, type CardsStatus } from "@/api/library";
import { Button } from "@/components/ui/Button";
import { CREATOR_TYPES } from "@/lib/creatorTypes";
import { useDialogTheme } from "@/lib/dialogTheme";
import { resolveLanguage, useT } from "@/lib/i18n";
import { cn } from "@/lib/utils";

const GAP = 8;

/** Which creator types the packs draw from, none picked = all of them. */
export function TypePick({ status }: { status: CardsStatus }) {
  const t = useT();
  const dlg = useDialogTheme();
  const button = useRef<HTMLSpanElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState<{ left: number; top: number } | null>(null);
  // (at once, the backend takes a moment to count)
  const [only, setOnly] = useState(status.onlyTypes);
  useEffect(() => setOnly(status.onlyTypes), [status.onlyTypes]);

  useLayoutEffect(() => {
    if (!open || !button.current || !menu.current) return setAt(null);
    const b = button.current.getBoundingClientRect();
    const { offsetWidth: w, offsetHeight: h } = menu.current;
    setAt({
      left: Math.max(GAP, Math.min(b.left, window.innerWidth - w - GAP)),
      top: Math.max(GAP, Math.min(b.bottom + GAP, window.innerHeight - h - GAP)),
    });
  }, [open]);
  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close();
    const onDown = (e: PointerEvent) => {
      const on = e.target as Node;
      if (!menu.current?.contains(on) && !button.current?.contains(on)) close();
    };
    window.addEventListener("resize", close);
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("wheel", close, { passive: true });
    return () => {
      window.removeEventListener("resize", close);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("wheel", close);
    };
  }, [open]);

  const pick = (next: string[]) => {
    setOnly(next);
    cardsSetTypes(next).catch(() => setOnly(status.onlyTypes));
  };
  const count = (kind: string) => status.types.find((x) => x.kind === kind)?.pictures ?? 0;
  const rows = [...CREATOR_TYPES, { key: "none", label: "No type", color: "", Icon: null }].filter(
    (x) => count(x.key) > 0 || only.includes(x.key),
  );
  const picked = rows.filter((x) => only.includes(x.key));

  const row = (key: string, label: string, icon: React.ReactNode, on: boolean, n: number | null, act: () => void) => (
    <button
      key={key}
      type="button"
      role="menuitemcheckbox"
      aria-checked={on}
      onClick={act}
      className={cn("ctx-row flex w-full items-center gap-2.5 px-3 py-2 text-left text-sm text-zinc-200 transition-colors", dlg.menuRow)}
    >
      <span className="grid h-4 w-4 shrink-0 place-items-center text-zinc-400">{icon}</span>
      <span className="flex-1">{label}</span>
      {n != null && <span className="text-xs tabular-nums text-zinc-400">{n.toLocaleString(resolveLanguage())}</span>}
      <Check className={cn("h-4 w-4 shrink-0", dlg.accentText, !on && "invisible")} />
    </button>
  );

  return (
    <span ref={button} className="inline-flex">
      <Button
        variant="outline"
        aria-haspopup="menu"
        aria-expanded={open}
        title={`${t("Packs draw from")}: ${picked.length ? picked.map((x) => t(x.label)).join(", ") : t("All creators")}`}
        onClick={() => setOpen((o) => !o)}
        className="gap-2 px-3"
      >
        {picked.length ? (
          <span className="flex items-center gap-1.5">
            {picked.map(({ key, label, color, Icon }) =>
              Icon ? <Icon key={key} aria-label={t(label)} className={cn("h-4 w-4", color)} /> : <span key={key}>—</span>,
            )}
          </span>
        ) : (
          <Users className={cn("h-4 w-4", dlg.accentText)} />
        )}
        {picked.length < 2 && t(picked[0]?.label ?? "All creators")}
        <ChevronDown className={cn("h-4 w-4 opacity-70 transition-transform", open && "rotate-180")} />
      </Button>
      {open &&
        createPortal(
          <div
            ref={menu}
            role="menu"
            style={{ left: at?.left ?? 0, top: at?.top ?? 0, visibility: at ? undefined : "hidden" }}
            className="fixed z-[100]"
          >
            <div className={cn("ctx-menu min-w-[14rem] py-1", dlg.menu)}>
              <p className="px-3 pb-1.5 pt-2 text-xs text-zinc-400">{t("Packs draw from")}</p>
              {row("all", t("All creators"), <Users className="h-4 w-4" />, only.length === 0, null, () => pick([]))}
              <div className={cn("my-1 border-t", dlg.divider)} />
              {rows.map(({ key, label, color, Icon }) =>
                row(
                  key,
                  t(label),
                  Icon ? <Icon className={cn("h-4 w-4", color)} /> : "—",
                  only.includes(key),
                  count(key),
                  () => pick(only.includes(key) ? only.filter((k) => k !== key) : [...only, key]),
                ),
              )}
            </div>
          </div>,
          document.body,
        )}
    </span>
  );
}
