/**
 * The label of an edit version says how it was made: the editor's tools, in the order
 * they were used ("Expanded · Cropped"). Stored in English, shown translated; a label
 * that isn't made of tools (a file's name, "Phone") is shown as it is.
 */

/** The tools, as they're stored. "Watermark removed" alone is WM_VERSION_LABEL. */
export const VERSION_TOOLS = [
  "Erased",
  "Watermark removed",
  "Cut out",
  "Cropped",
  "Rotated",
  "Flipped",
  "Resized",
  "Upscaled",
  "Expanded",
  "Adjusted",
] as const;

export type VersionTool = (typeof VERSION_TOOLS)[number];

const SEP = " · ";

/** The tools of a label, or null when it isn't made of tools only. */
export function versionTools(label: string | null | undefined): VersionTool[] | null {
  if (!label) return null;
  const parts = label.split(SEP);
  return parts.every((p) => (VERSION_TOOLS as readonly string[]).includes(p)) ? (parts as VersionTool[]) : null;
}

/** The label for a list of tools (each once, in order), undefined for none. */
export function versionLabelOf(tools: readonly VersionTool[]): string | undefined {
  const once = [...new Set(tools)];
  return once.length ? once.join(SEP) : undefined;
}

/** A label as the user reads it. */
export function versionLabelText(label: string, t: (s: string) => string): string {
  const tools = versionTools(label);
  return tools ? tools.map((p) => t(p)).join(SEP) : label;
}
