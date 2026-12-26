import { Plus } from "lucide-react";
import type { Folder } from "../api";
import Sheet from "./Sheet";

interface Props {
  folders: Folder[];
  onAdd: () => void;
  onRemove: (path: string) => void;
  onClose: () => void;
}

export default function ExcludedSheet({ folders, onAdd, onRemove, onClose }: Props) {
  return (
    <Sheet title="Excluded folders" onClose={onClose}>
      <p>Environment Manager never reads these folders or anything in them.</p>
      <ul className="card rows">
        {folders.length === 0 && <li className="blank">No excluded folders</li>}
        {folders.map((folder) => (
          <li key={folder.path} className="row">
            <span title={folder.path}>{folder.label}</span>
            <button
              className="text-button"
              aria-label={`Include ${folder.label} again`}
              onClick={() => onRemove(folder.path)}
            >
              Include Again
            </button>
          </li>
        ))}
      </ul>
      <footer className="split">
        <button className="button" onClick={onAdd}>
          <Plus />
          Exclude Folder
        </button>
        <button className="button primary" data-autofocus onClick={onClose}>
          Done
        </button>
      </footer>
    </Sheet>
  );
}
