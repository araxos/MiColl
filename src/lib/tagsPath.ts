/** The link to the Tags page (pages/TagsPage) with these tags picked. */
export function tagsPath(tags: string[]): string {
  const q = new URLSearchParams();
  for (const t of tags) q.append("tag", t);
  const s = q.toString();
  return s ? `/tags?${s}` : "/tags";
}
