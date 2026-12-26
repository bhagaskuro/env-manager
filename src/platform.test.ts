import { afterEach, expect, test, vi } from "vitest";

const AGENTS = {
  mac: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)",
  windows: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0",
};

async function on(system: keyof typeof AGENTS) {
  vi.resetModules();
  vi.stubGlobal("navigator", { userAgent: AGENTS[system] });
  return import("./platform");
}

afterEach(() => vi.unstubAllGlobals());

const press = (key: string, held: object = {}) => ({ key, metaKey: false, ctrlKey: false, altKey: false, ...held });

test("speaks about the system it runs on", async () => {
  expect((await on("mac")).system.unlock).toBe("Touch ID");
  expect((await on("windows")).system.unlock).toBe("Windows Hello");
});

test("listens to the shortcuts of the system", async () => {
  const mac = await on("mac");
  expect(mac.isShortcut(press("s", { metaKey: true }), "s")).toBe(true);
  expect(mac.isShortcut(press("s", { ctrlKey: true }), "s")).toBe(false);
  const windows = await on("windows");
  expect(windows.isShortcut(press("s", { ctrlKey: true }), "s")).toBe(true);
  // With Caps Lock on.
  expect(windows.isShortcut(press("S", { ctrlKey: true }), "s")).toBe(true);
  // AltGr types a character on some keyboards, and arrives as Ctrl and Alt.
  expect(windows.isShortcut(press("s", { ctrlKey: true, altKey: true }), "s")).toBe(false);
  expect(windows.isShortcut(press("f"), "f")).toBe(false);
});
