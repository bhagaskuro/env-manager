import { useState, type FormEvent } from "react";
import * as api from "../api";
import { copyName } from "../format";
import Sheet from "./Sheet";

interface Props {
  project: api.Detail;
  file: api.EnvFile;
  onClose: () => void;
  onDone: (path: string) => void;
}

export default function DuplicateSheet({ project, file, onClose, onDone }: Props) {
  const [name, setName] = useState(() => copyName(project.files, file.path));
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure(null);
    try {
      const path = await api.duplicateFile(project.id, file.path, name);
      onClose();
      onDone(path);
    } catch (error) {
      setFailure(String(error));
      setBusy(false);
    }
  };

  return (
    <Sheet title={`Duplicate ${file.keySource ?? file.path}`} onClose={onClose}>
      <form onSubmit={submit}>
        <p>
          Makes a copy with values you can change, for example for production. It’s saved only in
          Environment Manager. Your {file.path} and the project folder stay as they are.
        </p>
        <div className="field">
          <label htmlFor="copy-name">Name</label>
          <div className="input">
            <input
              id="copy-name"
              data-autofocus
              autoComplete="off"
              autoCorrect="off"
              spellCheck={false}
              maxLength={40}
              value={name}
              onFocus={(event) => event.target.select()}
              onChange={(event) => setName(event.target.value)}
            />
          </div>
        </div>
        {failure && (
          <p className="failure" role="alert">
            {failure}
          </p>
        )}
        <footer>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button className="button primary" disabled={name.trim() === "" || busy}>
            Duplicate
          </button>
        </footer>
      </form>
    </Sheet>
  );
}
