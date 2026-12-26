import { describe, expect, it } from "vitest";
import type { Summary } from "./api";
import { copyName, filters, foundKeys, importedText, list, longDate, monogram, search, searchWords, shortDate } from "./format";

const at = (text: string) => new Date(text).getTime();
const now = at("2026-12-25T15:00:00");

describe("dates", () => {
  it.each([
    ["2026-12-25T00:01:00", "00:01"],
    ["2026-12-24T23:59:00", "Yesterday"],
    ["2026-12-22T10:00:00", "Tue"],
    ["2026-12-18T10:00:00", "18 Dec"],
    ["2025-12-18T10:00:00", "18 Dec 2025"],
    ["2026-12-26T10:00:00", "26 Dec"],
  ])("%s is short for %s", (date, expected) => {
    expect(shortDate(at(date), now)).toBe(expected);
  });

  it("reads well inside a sentence", () => {
    expect(longDate(at("2026-12-25T14:32:00"), now)).toBe("today at 14:32");
    expect(longDate(at("2026-12-24T09:10:00"), now)).toBe("yesterday at 09:10");
    expect(longDate(at("2026-12-18T09:10:00"), now)).toBe("on 18 Dec at 09:10");
  });
});

it.each([
  ["storefront-api", "sa"],
  ["webhooks", "we"],
  ["my_big.app", "mb"],
  [".dotfiles", "do"],
  ["x", "x"],
  ["---", "?"],
])("%s has the monogram %s", (name, expected) => {
  expect(monogram(name)).toBe(expected);
});

describe("search", () => {
  const project = (name: string, location: string, ...keys: string[]) =>
    ({ name, location, keys }) as Summary;
  const projects = [
    project("storefront-api", "github.com/acme", "PORT", "DATABASE_URL"),
    project("notes", "~/Projects/notes", "CACHE_URL", "DATABASE_NAME"),
  ];
  const found = (query: string) =>
    search(projects, searchWords(query)).map(({ project, key }) => [project.name, key]);

  it("shows everything without a query", () => {
    expect(found("  ")).toEqual([
      ["storefront-api", null],
      ["notes", null],
    ]);
  });

  it("matches names, locations and keys without caring about case", () => {
    expect(found("STORE")).toEqual([["storefront-api", null]]);
    expect(found("acme")).toEqual([["storefront-api", null]]);
    expect(found("port")).toEqual([["storefront-api", "PORT"]]);
    expect(found("nothing")).toEqual([]);
  });

  it("needs every word, and prefers one key that has them all", () => {
    expect(found("database url")).toEqual([
      ["storefront-api", "DATABASE_URL"],
      ["notes", "CACHE_URL"],
    ]);
    expect(found("notes database")).toEqual([["notes", "DATABASE_NAME"]]);
    expect(found("notes port")).toEqual([]);
  });

  it("points out only the keys that explain the match", () => {
    expect(foundKeys(projects[1], searchWords("database name"))).toEqual(["DATABASE_NAME"]);
    expect(foundKeys(projects[1], searchWords("notes"))).toEqual([]);
    expect(foundKeys(projects[1], [])).toEqual([]);
  });
});

it("joins names the way people do", () => {
  expect([[], ["Cursor"], ["Cursor", "Zed"], ["A", "B", "C"]].map(list)).toEqual([
    "",
    "Cursor",
    "Cursor and Zed",
    "A, B and C",
  ]);
});

it("doesn't ask for values in an excluded project", () => {
  const project = { missing: 2, excluded: false } as Summary;
  expect(filters.missing.test(project)).toBe(true);
  expect(filters.missing.test({ ...project, excluded: true })).toBe(false);
});

it("says what an import did", () => {
  const text = (projects: number, files: number, kept: number) => importedText({ projects, files, kept });
  expect(text(2, 3, 0)).toBe("Added 3 env files in 2 projects.");
  expect(text(1, 1, 1)).toBe(
    "Added 1 env file in 1 project. 1 env file here is newer or in use, and stayed as it is.",
  );
  expect(text(0, 0, 2)).toBe("Nothing added. 2 env files here are newer or in use, and stayed as they are.");
  expect(text(0, 0, 0)).toBe("Everything in that export is already here.");
});

it("suggests a name for a copy that is still free next to that file", () => {
  const files = [".env", "Production", "web/.env"].map((path) => ({ path }));
  expect(copyName(files, ".env")).toBe("Staging");
  expect(copyName(files, "web/.env")).toBe("Production");
  const all = ["production", "Staging", "Testing"].map((path) => ({ path }));
  expect(copyName(all, ".env")).toBe("");
});
