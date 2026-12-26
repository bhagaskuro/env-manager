import { readFileSync } from "node:fs";
import { join } from "node:path";

export const APP = "com.bhagaskuro.envmanager";
const PIPE = `\\\\.\\pipe\\${APP}.`;

/** Where to reach the app. */
export interface Address {
  path: string;
  /** The program itself. A Mac finds it by its ID. */
  program: string | null;
}

/** Where the app keeps its data, or `null` on a system that it doesn't run on. */
export function dataFolder(platform: string, home: string, localAppData: string | undefined) {
  if (platform === "darwin") return join(home, "Library/Application Support", APP);
  if (platform === "win32" && localAppData) return join(localAppData, APP);
  return null;
}

/**
 * On a Mac the app always listens in the same place. On Windows it picks a new name each time it
 * starts, and writes it down. `null` means that it has never been opened.
 */
export function findApp(platform: string, folder: string): Address | null {
  if (platform !== "win32") return { path: join(folder, "editor.sock"), program: null };
  try {
    const { pipe, app } = JSON.parse(readFileSync(join(folder, "editor.json"), "utf8"));
    if (typeof pipe !== "string" || !pipe.startsWith(PIPE) || typeof app !== "string") return null;
    return { path: pipe, program: app };
  } catch {
    return null;
  }
}
