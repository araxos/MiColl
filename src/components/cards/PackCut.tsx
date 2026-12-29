import { useEffect, useRef, type PointerEvent, type Ref, type RefObject } from "react";
import { motion } from "framer-motion";
import { CardFlare } from "@/components/cards/CardFlare";
import { CardBack, PackArt, useCardSkin } from "@/components/cards/PackArt";
import { useT } from "@/lib/i18n";
import { playPackOpen, tearSound, type TearSound } from "@/lib/packSound";
import { cn } from "@/lib/utils";
import { burnFront, CUT_AT, cutEdge, packCutLight, type CutState, type PackCutLight } from "@/lib/packCut";

/** The pack's height in widths. */
const TALL = 340 / 230;
/** How far the hand may be ahead of the cut and still pull it along. */
const REACH = 0.4;
/** From here on it opens by itself. */
const ENOUGH = 0.86;
/** The hand has to move this far (px) before it counts as cutting. */
const STEADY = 5;

/** How long the cards take to come out of the pack (ms). */
export const PACK_OUT_MS = 1150;
/** Where they are then, for the row of cards that takes over: up from the middle of the pack
    (in its heights), and how wide they are (in its widths). */
export const PACK_OUT = { up: 0.3, width: 0.84 };

const clamp = (v: number) => Math.min(1, Math.max(0, v));
const pt = (u: number, v: number) => `${(u * 100).toFixed(2)}% ${(((v + CUT_AT) / TALL) * 100).toFixed(2)}%`;
/** The cut from a to b as points. */
function edge(skin: string, a: number, b: number): string[] {
  const n = Math.max(1, Math.ceil(Math.abs(b - a) * 56));
  return Array.from({ length: n + 1 }, (_, i) => {
    const u = a + ((b - a) * i) / n;
    return pt(u, cutEdge(skin, u));
  });
}

/** Where the light of the cut is drawn, one for all packs of the window (making and taking it
    away would hold up the cards). */
export interface PackLight {
  host: RefObject<HTMLDivElement | null>;
  /** null = no WebGL. */
  get: () => PackCutLight | null;
}
export function usePackLight(skip: boolean): PackLight {
  const skin = useCardSkin();
  const host = useRef<HTMLDivElement>(null);
  const made = useRef<{ skin: string; light: PackCutLight | null }>(undefined);
  const get = () => {
    if (made.current?.skin !== skin) {
      made.current?.light?.stop();
      made.current = { skin, light: host.current && !skip ? packCutLight(host.current, skin) : null };
    }
    return made.current.light;
  };
  useEffect(
    () => () => {
      made.current?.light?.stop();
      made.current = undefined;
    },
    [],
  );
  return { host, get };
}

/** The hand: where it wants the cut to be, and whether it's down. Two packs cut together share it. */
export const newHand = () => ({ goal: 0, down: false, from: 0, shift: 0, moved: false, auto: false, nudge: 0 });
export type Hand = ReturnType<typeof newHand>;

/** Cut the pack open without the mouse (Space, Enter). */
export interface PackCutHandle {
  auto: () => void;
}

/**
 * A closed pack that's cut open by hand: hold the mouse button and pull from left to right,
 * slow or fast, in one go or in several. Height doesn't matter, only the way to the right.
 * Every theme cuts in its own way (packCut.ts). `out` = it's open, the cards come out.
 * Two next to each other share the `hand`: pulling at one cuts both.
 */
export function PackCut({
  out,
  may,
  onCut,
  light,
  handle,
  hand,
  pair,
}: {
  out: boolean;
  /** Asked before the first cut; false = not now. */
  may: () => boolean;
  /** It's cut through. */
  onCut: () => void;
  light: PackLight;
  handle?: Ref<PackCutHandle>;
  hand: RefObject<Hand>;
  /** Its side in a pair. The left one leads: it moves the hand along and says when it's through. */
  pair?: "left" | "right";
}) {
  const t = useT();
  const skin = useCardSkin();
  const packRef = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const zone = useRef<HTMLButtonElement>(null);
  const hintRef = useRef<HTMLParagraphElement>(null);
  const leads = pair !== "right";
  const calls = useRef({ may, onCut });
  calls.current = { may, onCut };

  const auto = () => {
    const h = hand.current;
    if (h.auto || h.goal >= 1 || !calls.current.may()) return;
    h.auto = true;
  };
  useEffect(() => {
    const set = (v: PackCutHandle | null) => {
      if (typeof handle === "function") handle(v);
      else if (handle) handle.current = v;
    };
    set({ auto });
    return () => set(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [handle]);

  useEffect(() => {
    const stage = light.host.current!;
    const gl = light.get();
    const burns = skin === "corruptruby";
    const s: CutState = { x: 0, y: 0, w: 1, cut: 0, speed: 0, heat: 0, lift: 0, burnt: 0, flash: 0, hint: 1, gone: 1 };
    let raf = 0;
    let before = performance.now();
    // the strip once it's off
    let off = -1;
    let hard = 1;
    let tear: TearSound | null = null;
    const frame = (now: number) => {
      // (the pack can be gone a moment before this is told to stop)
      if (!body.current) return;
      raf = requestAnimationFrame(frame);
      const dt = Math.min(0.05, Math.max(0, (now - before) / 1000));
      before = now;
      const h = hand.current;
      if (leads && h.auto && h.goal < 1) h.goal = clamp(h.goal + dt * 1.9);
      if (h.goal >= ENOUGH) h.goal = 1;

      // the blade follows the hand, a little soft
      const was = s.cut;
      if (off < 0) s.cut = h.goal - s.cut < 0.001 ? h.goal : s.cut + (h.goal - s.cut) * (1 - Math.exp(-dt * 24));
      const speed = dt ? (s.cut - was) / dt : 0;
      s.speed += (speed - s.speed) * (1 - Math.exp(-dt * 16));
      const busy = h.auto || (h.down && h.moved);
      if (leads && off < 0 && s.cut > was) tear ??= tearSound();
      tear?.at(off < 0 ? s.speed : 0, s.cut);
      const want = off >= 0 ? 0 : busy ? 1 : s.cut > 0 ? 0.32 + 0.1 * Math.sin(now / 260) : 0;
      s.heat += (want - s.heat) * (1 - Math.exp(-dt * (want > s.heat ? 18 : 7)));
      s.hint += ((busy || off >= 0 ? 0 : 1 + h.nudge) - s.hint) * (1 - Math.exp(-dt * 7));
      if (leads) h.nudge *= Math.exp(-dt * 1.4);
      s.flash *= Math.exp(-dt * 4.2);

      if (off < 0 && s.cut >= 0.999) {
        s.cut = 1;
        off = 0;
        hard = Math.min(3, Math.max(0.6, s.speed));
        s.flash = 1.1;
        gl?.burst(hard);
        if (leads) {
          tear?.stop();
          tear = null;
          playPackOpen();
          calls.current.onCut();
        }
      }
      if (off >= 0) off += dt;

      // Pyre: the strip burns away behind the blade, also while the hand rests
      if (burns) s.burnt = off < 0 ? Math.min(s.burnt + dt * 0.55, Math.max(s.burnt, s.cut - 0.13)) : Math.min(1.1, s.burnt + dt * 2.6);
      const angle = burns ? 0 : (2.5 + 7.5 * s.cut) * Math.min(1, s.cut * 7) + Math.min(3, s.speed) * 0.7;
      s.lift = off >= 0 ? 0 : Math.tan((angle * Math.PI) / 180);

      const area = stage.getBoundingClientRect();
      // (the front itself: when the cards are out it falls, and the edge with it)
      const r = body.current!.getBoundingClientRect();
      s.w = r.width;
      s.x = r.left - area.left;
      s.y = r.top - area.top + CUT_AT * r.width;

      const on = s.cut > 0;
      packRef.current!.toggleAttribute("data-cut", on);
      if (on) {
        if (s.cut !== was)
          body.current!.style.setProperty(
            "--pack-clip",
            `polygon(${[...edge(skin, 0, s.cut), pt(s.cut, -CUT_AT - 0.01), pt(1, -CUT_AT - 0.01), pt(1, TALL), pt(0, TALL)].join(",")})`,
          );
        // the pack trembles while it's cut, and jumps when it's through
        const shake = Math.min(1, s.speed / 2.4) * s.heat * 1.6;
        const kick = off >= 0 ? Math.exp(-off * 9) * Math.cos(off * 34) * 5 * Math.min(1.6, hard) : 0;
        body.current!.style.transform = `translate(${((Math.random() - 0.5) * shake).toFixed(2)}px, ${((Math.random() - 0.5) * shake + kick).toFixed(2)}px)`;

        const p = strip.current!;
        const left = burns ? s.burnt : 0;
        const gone = left >= s.cut || off > 1.1;
        p.style.visibility = gone ? "hidden" : "visible";
        if (!gone) {
          const side = burns
            ? Array.from({ length: 9 }, (_, i) => {
                const v = -CUT_AT + (CUT_AT * i) / 8;
                return pt(Math.min(s.cut, Math.max(0, left + burnFront(v))), v);
              }).reverse()
            : [pt(0, -CUT_AT)];
          const start = burns ? Math.min(s.cut, Math.max(0, left + burnFront(0))) : 0;
          p.style.setProperty("--pack-clip", `polygon(${[...side, pt(s.cut, -CUT_AT), ...edge(skin, s.cut, start)].join(",")})`);
          p.style.transformOrigin = `${(s.cut * 100).toFixed(2)}% ${((CUT_AT / TALL) * 100).toFixed(2)}%`;
          if (off < 0) p.style.transform = `rotate(${angle.toFixed(2)}deg)`;
          else if (!burns) {
            // it flies off to where the hand went, turning, and falls
            // (cyberpunk: its signal is lost on the way)
            const lost = skin === "cyberpunk" ? Math.min(1, off * 2.6) : 0;
            const x = (0.75 + 0.5 * hard) * off * r.width + (Math.random() < lost ? (Math.random() - 0.5) * 34 : 0);
            const y = (-1.5 * off + 1.9 * off * off) * r.width;
            p.style.transformOrigin = "50% 6%";
            p.style.transform = `translate(${x.toFixed(1)}px, ${y.toFixed(1)}px) perspective(700px) rotate(${(10 + off * 95).toFixed(1)}deg) rotateX(${(off * 260).toFixed(1)}deg)`;
            p.style.opacity = `${clamp(1.9 - off * 2.2) * (Math.random() < lost * 0.6 ? 0.15 : 1)}`;
          }
        }
      }
      if (hintRef.current) hintRef.current.style.opacity = `${clamp(off >= 0 ? 0 : busy ? 0.25 : 1)}`;
      if (off > 0.45) s.gone = clamp(1 - (off - 0.45) / 0.45);
      gl?.draw(s, dt);
    };
    raf = requestAnimationFrame(frame);
    return () => {
      cancelAnimationFrame(raf);
      tear?.stop();
      gl?.clear();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [skin]);

  /** Where the mouse is along the cut (0 = left end, 1 = right end). */
  const along = (e: PointerEvent) => {
    const r = packRef.current!.getBoundingClientRect();
    return (e.clientX - r.left) / r.width;
  };
  const tilt = (e: PointerEvent) => {
    const r = packRef.current!.getBoundingClientRect();
    const set = (k: string, v: number) => packRef.current!.style.setProperty(k, (Math.min(1, Math.max(0, v)) * 2 - 1).toFixed(3));
    set("--px", (e.clientX - r.left) / r.width);
    set("--py", (e.clientY - r.top) / r.height);
  };
  const down = (e: PointerEvent<HTMLButtonElement>) => {
    const h = hand.current;
    if (e.button !== 0 || h.auto || h.goal >= 1) return;
    e.preventDefault();
    if (!calls.current.may()) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const x = along(e);
    h.down = true;
    h.moved = false;
    h.from = e.clientX;
    // near the cut it jumps to the mouse, further right it goes along from where it is
    h.shift = x <= h.goal + REACH ? 0 : x - h.goal;
  };
  const move = (e: PointerEvent<HTMLButtonElement>) => {
    tilt(e);
    const h = hand.current;
    if (!h.down) return;
    if (!h.moved && Math.abs(e.clientX - h.from) < STEADY) return;
    h.moved = true;
    h.goal = Math.max(h.goal, clamp(along(e) - h.shift));
  };
  const up = () => {
    const h = hand.current;
    // only a click: show again how it goes
    if (h.down && !h.moved) h.nudge = 1.2;
    h.down = false;
  };

  return (
    <div ref={packRef} className="pack-cut relative isolate w-[min(17rem,38vh)]">
      {/* the cards wait in the pack, behind its front */}
      {out && (
        <div aria-hidden className="absolute inset-x-[8%] top-1/2">
          {[2, 1, 3, 0, 4].map((i, k) => (
            <motion.div
              key={i}
              className="absolute inset-x-0"
              initial={{ y: "-42%", rotate: 0 }}
              animate={{ y: `calc(-50% - min(17rem, 38vh) * ${(PACK_OUT.up * TALL).toFixed(3)})`, rotate: 0 }}
              transition={{ delay: 0.06 + k * 0.06, type: "spring", stiffness: 150, damping: 17 }}
              style={{ zIndex: 5 - k }}
            >
              <div className="hcard">
                <CardBack />
              </div>
            </motion.div>
          ))}
        </div>
      )}
      <motion.div
        className="relative z-10"
        initial={{ opacity: 0, y: 40, scale: 0.9 }}
        animate={out ? { opacity: 0, y: 190, scale: 0.94 } : { opacity: 1, y: 0, scale: 1 }}
        transition={out ? { delay: 0.42, duration: 0.55, ease: "easeIn" } : { duration: 0.35 }}
      >
        <div ref={body}>
          <div className="pack-tilt">
            <PackArt part="body" live />
          </div>
        </div>
      </motion.div>
      <div ref={strip} aria-hidden className="pointer-events-none invisible absolute inset-0 z-10">
        <PackArt part="piece" live />
      </div>
      {/* light out of the open pack */}
      {out && <CardFlare kind="pack" className="absolute inset-x-[4%] top-[12%] h-px" />}
      {!out && (
        <button
          ref={zone}
          type="button"
          aria-label={t("Open the pack")}
          onPointerDown={down}
          onPointerMove={move}
          onPointerUp={up}
          onPointerCancel={up}
          onLostPointerCapture={up}
          onPointerLeave={() => {
            if (hand.current.down) return;
            packRef.current?.style.removeProperty("--px");
            packRef.current?.style.removeProperty("--py");
          }}
          // (a screen reader's click: no mouse came down before)
          onClick={(e) => e.detail === 0 && auto()}
          className={cn(
            "pack-cut-zone absolute -bottom-4 -top-[28%] z-20 touch-none outline-none",
            // (in a pair they meet in the middle)
            pair === "left" ? "-left-[45%] right-[calc(var(--pair-gap)/-2)]" : pair === "right" ? "-right-[45%] left-[calc(var(--pair-gap)/-2)]" : "-inset-x-[45%]",
          )}
          tabIndex={leads ? undefined : -1}
        />
      )}
      {!out && leads && (
        <p
          ref={hintRef}
          style={pair && { transform: "translateX(calc(50% + var(--pair-gap) / 2))" }}
          className="pointer-events-none absolute inset-x-0 top-full mt-6 flex justify-center whitespace-nowrap text-center text-sm text-zinc-300"
        >
          {pair
            ? t("Hold the left mouse button and cut one pack open at the top, the other one opens with it")
            : t("Hold the left mouse button and cut the pack open at the top, from left to right")}
        </p>
      )}
    </div>
  );
}
