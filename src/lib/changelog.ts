// The newest release's notes from CHANGELOG.md (bundled at build time), for
// the Settings window. Older releases stay in the file only.
import changelog from "../../CHANGELOG.md?raw";

export interface Release {
  version: string;
  date: string | null;
  notes: string[];
}

/** First `## [x.y.z] - date` section with its `- ` bullets; skips `[Unreleased]`. */
export function latestRelease(text: string = changelog): Release | null {
  const lines = text.split(/\r?\n/);
  const start = lines.findIndex((l) => /^## \[\d[^\]]*\]/.test(l));
  if (start < 0) return null;
  const [, version, date] = lines[start].match(/^## \[([^\]]+)\](?:\s*-\s*(\S+))?/) ?? [];
  const notes: string[] = [];
  for (const line of lines.slice(start + 1)) {
    if (line.startsWith("## ")) break;
    const item = line.match(/^\s*[-*]\s+(.*)$/);
    if (item) notes.push(item[1].trim());
  }
  return { version, date: date ?? null, notes };
}
