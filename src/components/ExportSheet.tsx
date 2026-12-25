import { useState, type FormEvent } from "react";
import * as api from "../api";
import { count } from "../format";
import Passphrase, { MIN_PASSPHRASE } from "./Passphrase";
import Sheet from "./Sheet";

interface Props {
  project: api.Summary | null;
  total: number;
  onClose: () => void;
  onSaved: (message: string) => void;
}

export default function ExportSheet({ project, total, onClose, onSaved }: Props) {
  const [one, setOne] = useState(project !== null);
  const [encrypted, setEncrypted] = useState(true);
  const [passphrase, setPassphrase] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const ready = !encrypted || [...passphrase].length >= MIN_PASSPHRASE;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure(null);
    try {
      const path = await api.exportEnv(one && project ? project.id : null, encrypted ? passphrase : null);
      if (path !== null) {
        onSaved(`Exported to ${path}`);
        onClose();
      }
    } catch (error) {
      setFailure(String(error));
    } finally {
      setBusy(false);
    }
  };

  const option = (name: string, checked: boolean, choose: () => void, title: string, note: string) => (
    <label className="option">
      <input type="radio" name={name} checked={checked} onChange={choose} />
      <span>
        {title}
        <small>{note}</small>
      </span>
    </label>
  );

  return (
    <Sheet title="Export to JSON" onClose={onClose}>
      <form onSubmit={submit}>
        <fieldset>
          <legend>Projects</legend>
          {project && option("projects", one, () => setOne(true), "This project", project.name)}
          {option("projects", !one, () => setOne(false), "All projects", count(total, "project"))}
        </fieldset>
        <fieldset>
          <legend>Protection</legend>
          {option(
            "protection",
            encrypted,
            () => setEncrypted(true),
            "Encrypted",
            "Opens only with the passphrase below.",
          )}
          {option(
            "protection",
            !encrypted,
            () => setEncrypted(false),
            "Plain text",
            "Anyone who has the file can read every value.",
          )}
        </fieldset>
        {encrypted && (
          <Passphrase
            isNew
            value={passphrase}
            hint={`At least ${MIN_PASSPHRASE} characters. Keep it somewhere safe, it can’t be recovered.`}
            onChange={setPassphrase}
          />
        )}
        {failure && (
          <p className="failure" role="alert">
            {failure}
          </p>
        )}
        <footer>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button className="button primary" disabled={!ready || busy}>
            Export
          </button>
        </footer>
      </form>
    </Sheet>
  );
}
