import { useEffect, useState, type FormEvent } from "react";
import * as api from "../api";
import { count } from "../format";
import { system } from "../platform";
import Sheet from "./Sheet";

interface Props {
  revision: number;
  onClose: () => void;
  onDone: () => void;
}

/** An editor that asked to connect starts out checked, because that is what the question is about. */
const isOn = (editor: api.Editor) => editor.access === "allowed" || editor.access === "waiting";

function state(editor: api.Editor) {
  if (!editor.extension) return "Code folder only";
  if (editor.access === "waiting") return "Wants to connect";
  if (editor.connected) return "Connected";
  return editor.access === "allowed" ? "Connects when open" : "Extension";
}

export default function EditorsSheet({ revision, onClose, onDone }: Props) {
  const [editors, setEditors] = useState<api.Editor[] | null>(null);
  /** Only what the user changed, so a refresh doesn't undo it. */
  const [changes, setChanges] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    api.getEditors().then(
      (found) => current && setEditors(found),
      (error) => current && setFailure(String(error)),
    );
    return () => {
      current = false;
    };
  }, [revision]);

  const listed = editors ?? [];
  const wanted = (editor: api.Editor) => changes[editor.app] ?? isOn(editor);
  const added = listed.filter((e) => wanted(e) && e.access !== "allowed").length;
  const removed = listed.filter((e) => !wanted(e) && isOn(e)).length;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure(null);
    try {
      await api.connectEditors(listed.filter(wanted).map((e) => e.app));
      onClose();
    } catch (error) {
      setFailure(String(error));
    } finally {
      setBusy(false);
      onDone();
    }
  };

  return (
    <Sheet title="Which editors may connect?" onClose={onClose}>
      <form onSubmit={submit}>
        <p>
          A small extension tells Environment Manager which projects you open, and can put a saved .env
          back after a clone. Everything stays on this {system.computer}.
        </p>
        <fieldset disabled={busy}>
          <legend>Editors on this {system.computer}</legend>
          {editors?.length === 0 && <p>{system.noEditors}</p>}
          {listed.map((editor) => (
            <label key={editor.app} className={editor.extension ? "option" : "option off"}>
              <input
                type="checkbox"
                disabled={!editor.extension}
                checked={editor.extension && wanted(editor)}
                onChange={(event) => setChanges({ ...changes, [editor.app]: event.target.checked })}
              />
              <span title={editor.app}>{editor.name}</span>
              <small>{state(editor)}</small>
            </label>
          ))}
        </fieldset>
        <p className="hint">Editors without an extension still work through your code folder.</p>
        {failure && (
          <p className="failure" role="alert">
            {failure}
          </p>
        )}
        <footer>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button className="button primary" disabled={busy || added + removed === 0}>
            {busy ? "Connecting…" : added > 0 && removed === 0 ? `Connect ${count(added, "Editor")}` : "Save"}
          </button>
        </footer>
      </form>
    </Sheet>
  );
}
