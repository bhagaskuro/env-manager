import { useState } from "react";
import * as api from "../api";
import Sheet from "./Sheet";

interface Props {
  id: number;
  file: string;
  onClose: () => void;
  onDone: () => void;
}

export default function DeleteCopySheet({ id, file, onClose, onDone }: Props) {
  const [failure, setFailure] = useState<string | null>(null);
  const remove = async () => {
    try {
      await api.deleteCopy(id, file);
      onClose();
      onDone();
    } catch (error) {
      setFailure(String(error));
    }
  };
  return (
    <Sheet title={`Delete ${file}?`} onClose={onClose}>
      <p>
        Its values and history are saved only in Env Manager, so this can’t be undone. The env files in
        the project folder aren’t touched.
      </p>
      {failure && (
        <p className="failure" role="alert">
          {failure}
        </p>
      )}
      <footer>
        <button className="button" data-autofocus onClick={onClose}>
          Cancel
        </button>
        <button className="button danger" onClick={remove}>
          Delete
        </button>
      </footer>
    </Sheet>
  );
}
