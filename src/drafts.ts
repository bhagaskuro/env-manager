import { revealDraft, revealFile, saveDraft } from "./api";

export interface Draft {
  /** What is saved. */
  before: string;
  text: string;
}

type Store = {
  save: (id: number, path: string, text: string | null) => Promise<void>;
  /** What was kept from an earlier run, if anything. */
  load: (id: number, path: string) => Promise<Draft | null>;
};

/**
 * Edits of copies that aren't saved yet. They live outside the components, so locking or a look at
 * another file doesn't lose them. The app also keeps them, so neither does closing it.
 */
export class Drafts {
  /** `null` means there is none, and no entry means nobody looked yet. */
  #all = new Map<string, Draft | null>();
  #keeping = new Set<string>();
  #store: Store;

  constructor(store: Store) {
    this.#store = store;
  }

  get(id: number, path: string) {
    return this.#all.get(key(id, path));
  }

  isUnsaved(id: number, file: { path: string; unsaved: boolean }) {
    const draft = this.get(id, file.path);
    return draft === undefined ? file.unsaved : draft !== null && draft.text !== draft.before;
  }

  /** `null` when the edits are saved or no longer wanted. */
  set(id: number, path: string, draft: Draft | null) {
    this.#all.set(key(id, path), draft);
    void this.#keep(id, path);
  }

  async load(id: number, path: string) {
    const draft = await this.#store.load(id, path);
    const newer = this.get(id, path);
    if (newer !== undefined) return newer;
    this.#all.set(key(id, path), draft);
    return draft;
  }

  /** For files that are deleted, or a whole project. */
  forget(id: number, paths?: string[]) {
    for (const entry of this.#all.keys()) {
      const isGone = paths ? paths.some((p) => entry === key(id, p)) : entry.startsWith(key(id, ""));
      if (isGone) this.#all.delete(entry);
    }
  }

  /** One at a time, so an older text never arrives last. Typing on meanwhile makes it go again. */
  async #keep(id: number, path: string) {
    const entry = key(id, path);
    if (this.#keeping.has(entry)) return;
    this.#keeping.add(entry);
    let kept: string | null | undefined;
    try {
      while (this.#all.has(entry)) {
        const text = this.isUnsaved(id, { path, unsaved: false }) ? this.#all.get(entry)!.text : null;
        if (text === kept) break;
        await this.#store.save(id, path, text);
        kept = text;
      }
    } catch {
      // The edits are still in the window. Saving them says what is wrong.
    } finally {
      this.#keeping.delete(entry);
    }
  }
}

const key = (id: number, path: string) => `${id}\n${path}`;

export const drafts = new Drafts({
  save: saveDraft,
  load: async (id, path) => {
    const [before, text] = await Promise.all([revealFile(id, path), revealDraft(id, path)]);
    return text === null ? null : { before, text };
  },
});
