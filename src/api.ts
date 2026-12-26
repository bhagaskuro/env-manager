import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Host = "github" | "gitlab" | "other" | "none";

export interface Summary {
  id: number;
  name: string;
  /** `github.com/acme`, or the folder when there is no remote. */
  location: string;
  host: Host;
  updatedAt: number;
  onDisk: boolean;
  excluded: boolean;
  /** Its folder is still read, so deleting it here would only bring it back. */
  watched: boolean;
  missing: number;
  /** Key names, for searching. */
  keys: string[];
}

export interface Folder {
  path: string;
  label: string;
}

export interface Overview {
  folders: Folder[];
  projects: Summary[];
  excluded: Folder[];
  /** Projects outside those folders, collected because they were opened in an editor. */
  outside: number;
  connectedEditors: string[];
  waitingEditors: string[];
}

export interface EnvKey {
  key: string;
  state: "set" | "missing" | "allowed" | "empty";
  /** Only defaults from an example file. Real values come from `revealValue`. */
  value: string | null;
}

export interface EnvFile {
  path: string;
  present: boolean;
  keySource: string | null;
  earlierVersions: number;
  /** Made in the app, so it can be edited here and has no file in the project's folder. */
  copy: boolean;
  /** A copy with edits that weren't saved before the app was closed. */
  unsaved: boolean;
  keys: EnvKey[];
}

export interface Detail extends Summary {
  repository: string | null;
  folder: string;
  files: EnvFile[];
  restore: Restorable | null;
}

/** Saved env files that the project's folder doesn't have. */
export interface Restorable {
  files: string[];
  values: number;
  updatedAt: number;
  /** The other clone they come from, if it isn't this one. */
  from: string | null;
}

export interface Editor {
  app: string;
  name: string;
  /** False for editors that only work through the code folder. */
  extension: boolean;
  access: "waiting" | "allowed" | "refused" | null;
  connected: boolean;
}

export interface HistoryEntry {
  at: number;
  /** The version just before this one, to read old values from. */
  before: number | null;
  changes: { key: string; kind: "added" | "changed" | "removed" }[];
  keys: number;
}

export interface PickedExport {
  name: string;
  encrypted: boolean;
}

export interface Imported {
  /** Projects that got something. */
  projects: number;
  /** Env files that are new here, or newer than what was saved. */
  files: number;
  /** Env files that say something else here, and stayed that way. */
  kept: number;
}

/** `blocked` was switched off in the system’s settings. `unavailable` is a build that isn't an app. */
export type LoginItem = "on" | "off" | "blocked" | "unavailable";

/** Points at one value, now or in an earlier version. */
export interface ValueRef {
  id: number;
  file: string;
  key: string;
  version?: number | null;
}

/** Asks who is there. `true` when that opened the app. */
export const unlock = () => invoke<boolean>("unlock");
export const lock = () => invoke<void>("lock");
export const noteActivity = () => invoke<void>("note_activity");

/** `null` while locked. */
export const getOverview = () => invoke<Overview | null>("overview");
export const getProject = (id: number) => invoke<Detail>("project", { id });
export const getHistory = (id: number, file: string) => invoke<HistoryEntry[]>("history", { id, file });
export const revealValue = (value: ValueRef) => invoke<string>("reveal_value", { ...value });
export const copyValue = (value: ValueRef) => invoke<void>("copy_value", { ...value });
/** Everything in one env file, the way it is written there. */
export const copyFile = (id: number, file: string) => invoke<void>("copy_file", { id, file });
/** Makes a copy that only this app has, and gives back its path. */
export const duplicateFile = (id: number, file: string, name: string) =>
  invoke<string>("duplicate_file", { id, file, name });
export const revealFile = (id: number, file: string) => invoke<string>("reveal_file", { id, file });
export const saveCopy = (id: number, file: string, text: string) =>
  invoke<void>("save_copy", { id, file, text });
/** Edits that weren't saved before the app was closed. */
export const revealDraft = (id: number, file: string) =>
  invoke<string | null>("reveal_draft", { id, file });
/** Keeps edits that aren't saved yet, or drops them with `null`. */
export const saveDraft = (id: number, file: string, text: string | null) =>
  invoke<void>("save_draft", { id, file, text });
/** For copies, and for env files that are gone from the project's folder. */
export const deleteFiles = (id: number, files: string[]) => invoke<void>("delete_files", { id, files });
/** For projects whose folder isn't read any more. */
export const deleteProject = (id: number) => invoke<void>("delete_project", { id });
/** Gives back where the file was saved, or `null` after a cancel. */
export const exportFile = (id: number, file: string) =>
  invoke<string | null>("export_file", { id, file });
export const setAllowedEmpty = (value: ValueRef, allow: boolean) =>
  invoke<void>("set_allowed_empty", { ...value, allow });

/** Gives back where the file was saved, or `null` after a cancel. */
export const exportEnv = (id: number | null, passphrase: string | null) =>
  invoke<string | null>("export_env", { id, passphrase });

/** Lets the user choose an exported file, for the two below. `null` after a cancel. */
export const pickExport = () => invoke<PickedExport | null>("pick_export");
export const importExport = (passphrase: string | null) =>
  invoke<Imported>("import_export", { passphrase });
/** Gives back where the readable copy was saved, or `null` after a cancel. */
export const decryptExport = (passphrase: string | null) =>
  invoke<string | null>("decrypt_export", { passphrase });

export const addFolder = () => invoke<void>("add_folder");
export const removeFolder = (path: string) => invoke<void>("remove_folder", { path });

/** Gives back the files that were written. Files that were already there are left alone. */
export const restore = (id: number) => invoke<string[]>("restore", { id });

/** With `forget`, everything saved for the project is deleted too. */
export const excludeProject = (id: number, forget: boolean) =>
  invoke<void>("exclude_project", { id, forget });
export const excludeFolder = () => invoke<void>("exclude_folder");
export const includeFolder = (path: string) => invoke<void>("include_folder", { path });

export const getEditors = () => invoke<Editor[]>("editors");
/** Makes these the only connected editors, and installs the extension where it's new. */
export const connectEditors = (apps: string[]) => invoke<void>("connect_editors", { apps });

export const getLoginItem = () => invoke<LoginItem>("login_item");
/** Gives back what it is afterwards. */
export const setLoginItem = (on: boolean) => invoke<LoginItem>("set_login_item", { on });

export const openRepository = (id: number) => invoke<void>("open_repository", { id });
export const showInFolder = (id: number) => invoke<void>("show_in_folder", { id });

interface Events {
  "projects-changed": null;
  "editors-changed": null;
  "scan-started": null;
  locked: null;
  "window-reopened": null;
  /** A click on a notification about this project. */
  "show-project": number;
}

/** Calls back on every event until the returned function is called. */
export function on<E extends keyof Events>(event: E, callback: (payload: Events[E]) => void) {
  const stop = listen<Events[E]>(event, ({ payload }) => callback(payload));
  return () => void stop.then((unlisten) => unlisten());
}
