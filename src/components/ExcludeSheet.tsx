import { useState, type FormEvent } from "react";
import * as api from "../api";
import { drafts } from "../drafts";
import Sheet from "./Sheet";

interface Props {
  project: api.Summary;
  onClose: () => void;
  onDone: () => void;
}

export default function ExcludeSheet({ project, onClose, onDone }: Props) {
  const [forget, setForget] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure(null);
    try {
      await api.excludeProject(project.id, forget);
      if (forget) drafts.forget(project.id);
      onClose();
      onDone();
    } catch (error) {
      setFailure(String(error));
      setBusy(false);
    }
  };

  const option = (value: boolean, title: string, note: string) => (
    <label className="option">
      <input type="radio" name="saved" checked={forget === value} onChange={() => setForget(value)} />
      <span>
        {title}
        <small>{note}</small>
      </span>
    </label>
  );

  return (
    <Sheet title={`Exclude ${project.name}?`} onClose={onClose}>
      <form onSubmit={submit}>
        <p>Environment Manager stops reading this folder. The env files in the folder itself aren’t touched.</p>
        <fieldset>
          <legend>What is already saved</legend>
          {option(false, "Keep it", "The project stays in the list as it is now.")}
          {option(true, "Delete it", "Removes its saved env files, the copies you made here, and their history. This can’t be undone.")}
        </fieldset>
        {failure && (
          <p className="failure" role="alert">
            {failure}
          </p>
        )}
        <footer>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button className={forget ? "button danger" : "button primary"} disabled={busy}>
            {forget ? "Exclude and Delete" : "Exclude"}
          </button>
        </footer>
      </form>
    </Sheet>
  );
}
