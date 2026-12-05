/**
 * The template editor in its own window (?template=<id>), so MiColl stays usable next to
 * it. The template to edit waits in localStorage (Tauri windows share it), the window
 * reads it once. A save tells the other windows with TEMPLATES_SAVED.
 */
export interface TemplatePayload {
  raw: string;
  fileName?: string;
}

/** Sent to every window after the editor saved: { msg } is the line to show. */
export const TEMPLATES_SAVED = "micoll://templates-saved";

const keyFor = (id: string) => `micoll.templateEditor.${id}`;

/** Where the editor window was (logical px), it opens there again. */
export interface TemplateWindowBounds {
  x: number;
  y: number;
  w: number;
  h: number;
}
const BOUNDS_KEY = "micoll.templateWindowBounds";

export function saveTemplateWindowBounds(b: TemplateWindowBounds): void {
  try {
    localStorage.setItem(BOUNDS_KEY, JSON.stringify(b));
  } catch {
    /* ignore */
  }
}

function savedBounds(): TemplateWindowBounds | null {
  try {
    const o = JSON.parse(localStorage.getItem(BOUNDS_KEY) ?? "null") as TemplateWindowBounds | null;
    return o && [o.x, o.y, o.w, o.h].every((n) => typeof n === "number" && Number.isFinite(n)) ? o : null;
  } catch {
    return null;
  }
}

/**
 * Open the editor window (empty, or with a template to edit). false = it was already
 * open, it's brought to the front and keeps what it has.
 */
export async function openTemplateWindow(initial: TemplatePayload | null, title: string): Promise<boolean> {
  const id = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
  localStorage.setItem(keyFor(id), JSON.stringify(initial));
  const { invoke } = await import("@tauri-apps/api/core");
  try {
    const opened = await invoke<boolean>("open_template_editor", { id, title, bounds: savedBounds() });
    if (!opened) localStorage.removeItem(keyFor(id));
    return opened;
  } catch (e) {
    localStorage.removeItem(keyFor(id));
    throw e;
  }
}

// cache per id, React StrictMode mounts twice in dev
const cache = new Map<string, TemplatePayload | null>();

/** Read and remove the window's template. null = a new one. */
export function takeTemplatePayload(id: string): TemplatePayload | null {
  if (cache.has(id)) return cache.get(id) ?? null;
  const raw = localStorage.getItem(keyFor(id));
  localStorage.removeItem(keyFor(id));
  let parsed: TemplatePayload | null = null;
  if (raw) {
    try {
      const o = JSON.parse(raw) as TemplatePayload | null;
      parsed = o && typeof o.raw === "string" ? o : null;
    } catch {
      parsed = null;
    }
  }
  cache.set(id, parsed);
  return parsed;
}
