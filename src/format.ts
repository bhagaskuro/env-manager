import type { EnvFile, Imported, Summary } from "./api";

const DAY = 24 * 60 * 60 * 1000;
const format = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat("en-GB", options);
const time = format({ hour: "2-digit", minute: "2-digit" });
const weekday = format({ weekday: "short" });
const dayMonth = format({ day: "numeric", month: "short" });
const fullDate = format({ day: "numeric", month: "short", year: "numeric" });

function daysAgo(ms: number, now: number) {
  const midnight = (value: number) => new Date(value).setHours(0, 0, 0, 0);
  // Rounded, because a day is 23 or 25 hours long when the clocks change.
  return Math.round((midnight(now) - midnight(ms)) / DAY);
}

/** For lists: `14:32`, `Yesterday`, `Tue`, `18 Dec`, `18 Dec 2024`. */
export function shortDate(ms: number, now = Date.now()) {
  const days = daysAgo(ms, now);
  if (days === 0) return time.format(ms);
  if (days === 1) return "Yesterday";
  if (days > 1 && days < 7) return weekday.format(ms);
  const sameYear = new Date(ms).getFullYear() === new Date(now).getFullYear();
  return (sameYear ? dayMonth : fullDate).format(ms);
}

/** For sentences: `today at 14:32`, `yesterday at 09:10`, `on 18 Dec at 14:32`. */
export function longDate(ms: number, now = Date.now()) {
  const days = daysAgo(ms, now);
  const day = days === 0 ? "today" : days === 1 ? "yesterday" : `on ${dateOnly(ms, now)}`;
  return `${day} at ${time.format(ms)}`;
}

function dateOnly(ms: number, now: number) {
  const sameYear = new Date(ms).getFullYear() === new Date(now).getFullYear();
  return (sameYear ? dayMonth : fullDate).format(ms);
}

export function monogram(name: string) {
  const words = name.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const letters = words.length > 1 ? words.slice(0, 2).map((w) => [...w][0]) : [...(words[0] ?? "?")];
  return letters.slice(0, 2).join("").toLowerCase();
}

export function count(n: number, one: string, many = `${one}s`) {
  return `${n} ${n === 1 ? one : many}`;
}

/** `Cursor`, `Cursor and Zed`, `Cursor, Zed and Nova`. */
export function list(names: string[]) {
  const last = names[names.length - 1] ?? "";
  return names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${last}` : last;
}

export const filters = {
  all: { title: "All projects", test: () => true },
  missing: { title: "Missing values", test: (p: Summary) => p.missing > 0 && !p.excluded },
  gone: { title: "Not on disk", test: (p: Summary) => !p.onDisk },
  github: { title: "GitHub", test: (p: Summary) => p.host === "github" },
  gitlab: { title: "GitLab", test: (p: Summary) => p.host === "gitlab" },
  other: { title: "Other hosts", test: (p: Summary) => p.host === "other" },
  none: { title: "No remote", test: (p: Summary) => p.host === "none" },
} satisfies Record<string, { title: string; test: (project: Summary) => boolean }>;

export type Filter = keyof typeof filters;

export const searchWords = (query: string) => query.toLowerCase().split(/\s+/).filter(Boolean);

/** Words the project's name or location doesn't already cover. */
function openWords(project: Summary, words: string[]) {
  const title = `${project.name} ${project.location}`.toLowerCase();
  return words.filter((word) => !title.includes(word));
}

/** The keys a search is about: those with every word, or else those with at least one. */
export function foundKeys(project: Summary, words: string[]) {
  const open = openWords(project, words);
  if (open.length === 0) return [];
  const has = (key: string) => (word: string) => key.toLowerCase().includes(word);
  const best = project.keys.filter((key) => open.every(has(key)));
  return best.length > 0 ? best : project.keys.filter((key) => open.some(has(key)));
}

export interface Match {
  project: Summary;
  /** The key that matched, when the name and location alone don't explain the match. */
  key: string | null;
}

/** Every word has to be in the name, the location or a key. No words means no search. */
export function search(projects: Summary[], words: string[]): Match[] {
  return projects.flatMap((project) => {
    const inKeys = (word: string) => project.keys.some((key) => key.toLowerCase().includes(word));
    if (!openWords(project, words).every(inKeys)) return [];
    return { project, key: foundKeys(project, words)[0] ?? null };
  });
}

export function importedText({ projects, files, kept }: Imported) {
  const stayed = `${count(kept, "env file")} here ${kept === 1 ? "is" : "are"} newer or in use, and stayed as ${kept === 1 ? "it is" : "they are"}.`;
  if (files === 0) return kept === 0 ? "Everything in that export is already here." : `Nothing added. ${stayed}`;
  const added = `Added ${count(files, "env file")} in ${count(projects, "project")}.`;
  return kept === 0 ? added : `${added} ${stayed}`;
}

const COPY_NAMES = ["Production", "Staging", "Testing"];

/** A name for a copy that the env files next to it don't have yet. */
export function copyName(files: Pick<EnvFile, "path">[], from: string) {
  const dir = from.slice(0, from.lastIndexOf("/") + 1);
  const isFree = (name: string) =>
    !files.some((f) => f.path.toLowerCase() === (dir + name).toLowerCase());
  return COPY_NAMES.find(isFree) ?? "";
}
