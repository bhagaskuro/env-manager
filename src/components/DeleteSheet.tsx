import { useState } from "react";
import Sheet from "./Sheet";

interface Props {
  title: string;
  /** What is lost. */
  children: string;
  onDelete: () => Promise<void>;
  onClose: () => void;
}

export default function DeleteSheet({ title, children, onDelete, onClose }: Props) {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const remove = async () => {
    setBusy(true);
    setFailure(null);
    try {
      await onDelete();
      onClose();
    } catch (error) {
      setFailure(String(error));
      setBusy(false);
    }
  };
  return (
    <Sheet title={title} onClose={onClose}>
      <p>{children}</p>
      {failure && (
        <p className="failure" role="alert">
          {failure}
        </p>
      )}
      <footer>
        <button className="button" data-autofocus onClick={onClose}>
          Cancel
        </button>
        <button className="button danger" disabled={busy} onClick={remove}>
          Delete
        </button>
      </footer>
    </Sheet>
  );
}
