import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { HelpCircle, type LucideIcon } from "lucide-react";
import { useDialogTheme } from "@/lib/dialogTheme";
import { cn } from "@/lib/utils";

/** Room to the icon and to the window's edge. */
const GAP = 8;

/**
 * A small question mark that shows its text on hover, focus or click, for what doesn't
 * have to be read every time. In a portal, the panels clip what sticks out of them.
 * It takes no width, so it never wraps away from the words before it: the parent has pr-8.
 */
export function HelpTip({ label, children, className }: { label: string; children: ReactNode; className?: string }) {
  const dlg = useDialogTheme();
  const id = useId();
  const icon = useRef<HTMLButtonElement>(null);
  const tip = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    if (!open || !icon.current || !tip.current) return setAt(null);
    const i = icon.current.getBoundingClientRect();
    const { offsetWidth: w, offsetHeight: h } = tip.current;
    const below = i.bottom + GAP;
    setAt({
      left: Math.max(GAP, Math.min(i.left + i.width / 2 - w / 2, window.innerWidth - w - GAP)),
      top: below + h + GAP > window.innerHeight && i.top - GAP - h > GAP ? i.top - GAP - h : below,
    });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  return (
    <>
      <button
        ref={icon}
        type="button"
        aria-label={label}
        aria-describedby={open ? id : undefined}
        onMouseEnter={() => setOpen(true)}
        onMouseLeave={() => setOpen(false)}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        onClick={() => setOpen(true)}
        className={cn(
          "-my-1 -mr-[1.875rem] ml-1.5 inline-grid h-6 w-6 shrink-0 cursor-help place-items-center rounded-full align-middle outline-none transition-opacity focus-visible:opacity-100",
          open ? "opacity-100" : "opacity-55",
          dlg.accentText,
          className,
        )}
      >
        <HelpCircle className="h-4 w-4" />
      </button>
      {open &&
        createPortal(
          <div
            ref={tip}
            id={id}
            role="tooltip"
            style={{ left: at?.left ?? 0, top: at?.top ?? 0, visibility: at ? undefined : "hidden" }}
            className="pointer-events-none fixed z-[120] w-max max-w-[21rem]"
          >
            <div className={cn("space-y-2.5 px-4 py-3.5 text-[13px] leading-snug text-zinc-100", dlg.menu)}>{children}</div>
          </div>,
          document.body,
        )}
    </>
  );
}

/** One thing in a HelpTip, with its icon. `sub` is the small print. */
export function HelpRow({ icon: Icon, sub, children }: { icon: LucideIcon; sub?: ReactNode; children: ReactNode }) {
  const dlg = useDialogTheme();
  return (
    <div className="flex gap-3">
      <Icon className={cn("mt-px h-4 w-4 shrink-0", dlg.accentText)} />
      <div>
        {children}
        {sub && <p className="mt-0.5 text-xs text-zinc-300">{sub}</p>}
      </div>
    </div>
  );
}
