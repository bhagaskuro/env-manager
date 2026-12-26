import { useState, type FormEvent } from "react";
import * as api from "../api";
import { importedText } from "../format";
import Passphrase from "./Passphrase";
import Sheet from "./Sheet";

interface Props {
  file: api.PickedExport;
  onClose: () => void;
  onDone: (message: string) => void;
}

const MERGING =
  "Nothing saved here is lost: a newer env file replaces an older one, which goes to its history.";

export default function ImportSheet({ file, onClose, onDone }: Props) {
  const [readable, setReadable] = useState(false);
  const [passphrase, setPassphrase] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure(null);
    try {
      const secret = file.encrypted ? passphrase : null;
      if (readable) {
        const path = await api.decryptExport(secret);
        if (path === null) return;
        onDone(`Readable copy saved to ${path}`);
      } else {
        onDone(importedText(await api.importExport(secret)));
      }
      onClose();
    } catch (error) {
      setFailure(String(error));
    } finally {
      setBusy(false);
    }
  };

  const option = (value: boolean, title: string, note: string) => (
    <label className="option">
      <input type="radio" name="use" checked={readable === value} onChange={() => setReadable(value)} />
      <span>
        {title}
        <small>{note}</small>
      </span>
    </label>
  );

  return (
    <Sheet title={`Import ${file.name}`} onClose={onClose}>
      <form onSubmit={submit}>
        {file.encrypted ? (
          <>
            <fieldset>
              <legend>What to do with it</legend>
              {option(false, "Add its projects to Environment Manager", MERGING)}
              {option(true, "Save a readable copy", "Anyone who has that copy can read every value.")}
            </fieldset>
            <Passphrase value={passphrase} hint="The one used when exporting." onChange={setPassphrase} />
          </>
        ) : (
          <p>
            Adds its projects to Environment Manager. {MERGING} Anyone who has this file can read every
            value, so delete it once you no longer need it.
          </p>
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
          <button className="button primary" disabled={(file.encrypted && passphrase === "") || busy}>
            {readable ? "Save Copy" : "Import"}
          </button>
        </footer>
      </form>
    </Sheet>
  );
}
