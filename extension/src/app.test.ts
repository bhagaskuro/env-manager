import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "vitest";
import { dataFolder, findApp } from "./app";

test("knows where the app keeps its data", () => {
  expect(dataFolder("darwin", "/Users/me", undefined)).toBe(
    join("/Users/me", "Library/Application Support/com.bhagaskuro.envmanager"),
  );
  expect(dataFolder("win32", "", "/Local")).toBe(join("/Local", "com.bhagaskuro.envmanager"));
  expect(dataFolder("win32", "", undefined)).toBeNull();
  expect(dataFolder("linux", "/home/me", undefined)).toBeNull();
});

test("a Mac always has the same socket", () => {
  expect(findApp("darwin", "/data")).toEqual({ path: join("/data", "editor.sock"), program: null });
});

test("Windows reads the name of the pipe that the app wrote down", () => {
  const folder = mkdtempSync(join(tmpdir(), "env-"));
  const write = (text: string) => writeFileSync(join(folder, "editor.json"), text);
  expect(findApp("win32", folder)).toBeNull();

  const pipe = "\\\\.\\pipe\\com.bhagaskuro.envmanager.0a1b";
  const app = "C:\\Apps\\env-manager.exe";
  write(JSON.stringify({ pipe, app }));
  expect(findApp("win32", folder)).toEqual({ path: pipe, program: app });

  for (const bad of [
    "",
    "null",
    "{}",
    JSON.stringify({ pipe }),
    // Opening another computer's pipe would log in there.
    JSON.stringify({ pipe: "\\\\server\\pipe\\com.bhagaskuro.envmanager.0a1b", app }),
  ]) {
    write(bad);
    expect(findApp("win32", folder)).toBeNull();
  }
});
