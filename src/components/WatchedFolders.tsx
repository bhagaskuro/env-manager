import { Plug, Plus, X } from "lucide-react";
import type { Overview } from "../api";
import { count, list, longDate } from "../format";
import { usePopover } from "../usePopover";

interface Props {
  overview: Overview;
  scanning: boolean;
  onAddFolder: () => void;
  onRemoveFolder: (path: string) => void;
  onEditors: () => void;
}

export default function WatchedFolders(props: Props) {
  const { overview, scanning, onAddFolder, onRemoveFolder, onEditors } = props;
  const { open, setOpen, root, toggle } = usePopover();
  const { folders, projects, outside, connectedEditors, waitingEditors } = overview;
  const lastChange = Math.max(0, ...projects.map((p) => p.updatedAt));

  const watching = folders.length === 1 ? folders[0].label : count(folders.length, "folder");
  const status = folders.length === 0 ? "No code folder yet" : `Watching ${watching}`;
  const changed = lastChange > 0 ? `Last change ${longDate(lastChange)}` : "No projects yet";

  return (
    <div className="watched" ref={root}>
      {open && (
        <div className="popover" id="watched-folders">
          <h3>Code folders</h3>
          <p>
            {folders.length === 0
              ? "Choose where you keep your projects. Every project in it is added here on its own, now and later."
              : "Every project in here is added on its own."}
          </p>
          <ul>
            {folders.map((folder) => (
              <li key={folder.path}>
                <span title={folder.path}>{folder.label}</span>
                <button
                  className="icon-button"
                  aria-label={`Stop watching ${folder.label}`}
                  title="Stop watching. Saved env files stay."
                  onClick={() => onRemoveFolder(folder.path)}
                >
                  <X />
                </button>
              </li>
            ))}
          </ul>
          <button className="button" disabled={scanning} onClick={onAddFolder}>
            <Plus />
            Add Folder
          </button>
          {outside > 0 && (
            <p className="outside">
              {folders.length === 0
                ? `${count(outside, "project")} came in because you opened ${outside === 1 ? "it" : "them"} in an editor.`
                : `Also ${count(outside, "project")} from elsewhere, opened in an editor.`}
            </p>
          )}
          <h3>Editors</h3>
          <p>{connectedEditors.length > 0 ? `${list(connectedEditors)} connected` : "None connected"}</p>
          <button
            className="button"
            onClick={() => {
              setOpen(false);
              onEditors();
            }}
          >
            <Plug />
            Connect Editors
          </button>
        </div>
      )}
      {waitingEditors.length > 0 && (
        <button className="status" onClick={onEditors}>
          <span className="dot off" />
          <span>
            <strong>
              {waitingEditors.length === 1 ? waitingEditors[0] : `${waitingEditors.length} editors`}
            </strong>
            <small>{waitingEditors.length === 1 ? "Wants" : "Want"} to connect</small>
          </span>
        </button>
      )}
      <button
        ref={toggle}
        className="status"
        aria-expanded={open}
        aria-controls="watched-folders"
        onClick={() => setOpen(!open)}
      >
        <span className={folders.length > 0 ? "dot" : "dot off"} />
        <span>
          <strong>{scanning ? "Looking for env files…" : status}</strong>
          <small>{folders.length === 0 && !scanning ? "Click to choose one" : changed}</small>
        </span>
      </button>
    </div>
  );
}
