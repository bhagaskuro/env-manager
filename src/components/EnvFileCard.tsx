import { useState } from "react";
import { Copy, CopyPlus, Download, Pencil, Trash2 } from "lucide-react";
import * as api from "../api";
import KeyRow from "./KeyRow";

interface Props {
  project: api.Detail;
  file: api.EnvFile;
  revision: number;
  isFound: (entry: api.EnvKey) => boolean;
  run: (action: () => Promise<void>) => void;
  /** Loads the project again after a change, and says what was done. */
  onChanged: (message: string) => Promise<void>;
  onTell: (message: string) => void;
  onCopy: (value: api.ValueRef) => void;
  onCopyFile: (id: number, file: api.EnvFile) => void;
  onAllowEmpty: (value: api.ValueRef, allow: boolean) => void;
  onDuplicate: () => void;
  onDelete: () => void;
}

interface Draft {
  before: string;
  text: string;
}

/** Unsaved edits. Kept out here, so locking or a look at another file doesn’t lose them. */
const drafts = new Map<string, Draft>();
const draftKey = (id: number, path: string) => `${id}\n${path}`;

export function hasUnsavedEdits(id: number, path: string) {
  const draft = drafts.get(draftKey(id, path));
  return draft !== undefined && draft.text !== draft.before;
}
/** Forgets the edits of one file, or of the whole project. */
export function dropDrafts(id: number, path?: string) {
  for (const key of drafts.keys()) {
    if (path === undefined ? key.startsWith(draftKey(id, "")) : key === draftKey(id, path)) {
      drafts.delete(key);
    }
  }
}

export default function EnvFileCard(props: Props) {
  const { project, file, revision, isFound, run, onChanged, onTell } = props;
  const { onCopy, onCopyFile, onAllowEmpty, onDuplicate, onDelete } = props;
  const id = draftKey(project.id, file.path);
  const [draft, setDraft] = useState(() => drafts.get(id) ?? null);

  const change = (next: Draft | null) => {
    if (next) drafts.set(id, next);
    else drafts.delete(id);
    setDraft(next);
  };
  const edit = () =>
    run(async () => {
      const text = await api.revealFile(project.id, file.path);
      change({ before: text, text });
    });
  const save = ({ text }: Draft) =>
    run(async () => {
      await api.saveCopy(project.id, file.path, text);
      change(null);
      await onChanged(`Saved ${file.path}`);
    });
  const exportFile = () =>
    run(async () => {
      const path = await api.exportFile(project.id, file.path);
      if (path !== null) onTell(`Exported to ${path}`);
    });

  const title = (
    <div className="title">
      <h2>{file.path}</h2>
      {file.copy && <p>Only in Env Manager</p>}
    </div>
  );

  if (draft) {
    const changed = draft.text !== draft.before;
    return (
      <section className="card editing" aria-label={file.path}>
        <header>
          {title}
          <div className="buttons">
            <button className="button" onClick={() => change(null)}>
              {changed ? "Discard Changes" : "Cancel"}
            </button>
            <button className="button primary" disabled={!changed} onClick={() => save(draft)}>
              Save
            </button>
          </div>
        </header>
        <textarea
          aria-label={`Contents of ${file.path}`}
          autoFocus
          wrap="off"
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          autoCorrect="off"
          placeholder="KEY=value"
          rows={Math.max(12, draft.text.split("\n").length + 1)}
          value={draft.text}
          onChange={(event) => change({ ...draft, text: event.target.value })}
          onKeyDown={(event) => {
            if (event.key !== "s" || !event.metaKey) return;
            event.preventDefault();
            if (changed) save(draft);
          }}
        />
      </section>
    );
  }

  return (
    <section className="card" aria-label={file.path}>
      <header>
        {title}
        {file.copy && (
          <button
            className="icon-button"
            aria-label={`Delete ${file.path}`}
            title="Delete"
            onClick={onDelete}
          >
            <Trash2 />
          </button>
        )}
        <div className="buttons">
          {file.copy ? (
            <>
              <button className="button" onClick={edit}>
                <Pencil />
                Edit
              </button>
              <button className="button" title="Save it as a file" onClick={exportFile}>
                <Download />
                Export File
              </button>
            </>
          ) : (
            <button
              className="button"
              title="Make a copy with its own values, for example for production"
              onClick={onDuplicate}
            >
              <CopyPlus />
              Duplicate
            </button>
          )}
          {file.keys.length > 0 && (
            <button
              className="button"
              title={`Copy everything in ${file.keySource ?? file.path}`}
              onClick={() => onCopyFile(project.id, file)}
            >
              <Copy />
              Copy All
            </button>
          )}
        </div>
      </header>
      {file.keys.length === 0 && <p className="blank">This file has no keys.</p>}
      {file.keys.map((entry) => {
        const value = { id: project.id, file: file.path, key: entry.key };
        return (
          <KeyRow
            key={entry.key}
            entry={entry}
            found={isFound(entry)}
            revision={revision}
            reveal={() => api.revealValue(value)}
            onCopy={() => onCopy(value)}
            onAllowEmpty={(allow) => onAllowEmpty(value, allow)}
          />
        );
      })}
    </section>
  );
}
