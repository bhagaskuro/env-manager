/** What the app calls things on each system. */
const MAC = {
  computer: "Mac",
  /** What opens the app, and what works when that doesn't. */
  unlock: "Touch ID",
  password: "Mac password",
  files: "Finder",
  loginSettings: "System Settings, under Login Items",
  noEditors: "No editors found in your Applications folder.",
};

const WINDOWS: typeof MAC = {
  computer: "PC",
  unlock: "Windows Hello",
  password: "Windows password",
  files: "File Explorer",
  loginSettings: "Settings, under Apps and Startup",
  noEditors: "No editors found among your installed apps.",
};

export const isWindows = navigator.userAgent.includes("Windows");
export const system = isWindows ? WINDOWS : MAC;

/** Whether this is the system's usual shortcut: ⌘S on a Mac, Ctrl+S on Windows. */
export function isShortcut(event: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey">, key: string) {
  const [main, other] = isWindows ? [event.ctrlKey, event.metaKey] : [event.metaKey, event.ctrlKey];
  return event.key.toLowerCase() === key && main && !other && !event.altKey;
}
