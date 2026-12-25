import { useState, type FormEvent } from "react";
import * as api from "../api";
import Passphrase from "./Passphrase";
import Sheet from "./Sheet";

interface Props {
  onClose: () => void;
  onSaved: (message: string) => void;
}

export default function OpenExportSheet({ onClose, onSaved }: Props) {
  const [passphrase, setPassphrase] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setFailure(null);
    try {
      const path = await api.decryptExport(passphrase);
      if (path !== null) {
        onSaved(`Readable copy saved to ${path}`);
        onClose();
      }
    } catch (error) {
      setFailure(String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Sheet title="Open an encrypted export" onClose={onClose}>
      <form onSubmit={submit}>
        <p>
          Pick the exported file, then choose where to save a readable copy. Anyone who has that copy can
          read every value.
        </p>
        <Passphrase value={passphrase} hint="The one used when exporting." onChange={setPassphrase} />
        {failure && (
          <p className="failure" role="alert">
            {failure}
          </p>
        )}
        <footer>
          <button type="button" className="button" onClick={onClose}>
            Cancel
          </button>
          <button className="button primary" disabled={passphrase === "" || busy}>
            Choose File
          </button>
        </footer>
      </form>
    </Sheet>
  );
}
