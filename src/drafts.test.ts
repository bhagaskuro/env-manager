import { describe, expect, it } from "vitest";
import { Drafts, type Draft } from "./drafts";

/** Stands in for the app, which answers only when told to. */
function setup(kept: Draft | null = null) {
  const saved: (string | null)[] = [];
  const waiting: (() => void)[] = [];
  const drafts = new Drafts({
    save: (_id, _path, text) => {
      saved.push(text);
      return new Promise((done) => waiting.push(done));
    },
    load: async () => kept,
  });
  const answer = async () => {
    waiting.shift()?.();
    await new Promise((done) => setTimeout(done));
  };
  const type = (text: string) => drafts.set(1, "Production", { before: "A=1", text });
  return { drafts, saved, answer, type };
}
const file = (unsaved: boolean) => ({ path: "Production", unsaved });

describe("unsaved edits", () => {
  it("are kept while typing, the last text always at the end", async () => {
    const { saved, answer, type } = setup();
    for (const text of ["A=1", "A=12", "A=123", "A=1234"]) type(text);
    expect(saved).toEqual([null]);
    await answer();
    expect(saved).toEqual([null, "A=1234"]);
    await answer();
    type("A=1");
    await answer();
    expect(saved).toEqual([null, "A=1234", null]);
  });

  it("don't come back after they were saved in the middle of keeping them", async () => {
    const { drafts, saved, answer, type } = setup();
    type("A=2");
    drafts.set(1, "Production", null);
    await answer();
    expect(saved).toEqual(["A=2", null]);
    expect(drafts.isUnsaved(1, file(true))).toBe(false);
  });

  it("are there again after a restart, unless there are newer ones", async () => {
    const { drafts, type } = setup({ before: "A=1", text: "A=old" });
    expect(drafts.isUnsaved(1, file(true))).toBe(true);
    expect((await drafts.load(1, "Production"))?.text).toBe("A=old");

    const other = setup({ before: "A=1", text: "A=old" });
    other.type("A=new");
    expect((await other.drafts.load(1, "Production"))?.text).toBe("A=new");
    type("A=new");
    drafts.forget(1);
    expect(drafts.get(1, "Production")).toBeUndefined();
  });

  it("of one project say nothing about another", () => {
    const { drafts, type } = setup();
    type("A=2");
    drafts.forget(11);
    drafts.forget(1, ["Staging"]);
    expect(drafts.isUnsaved(1, file(false))).toBe(true);
    drafts.forget(1, ["Production"]);
    expect(drafts.isUnsaved(1, file(false))).toBe(false);
  });
});
