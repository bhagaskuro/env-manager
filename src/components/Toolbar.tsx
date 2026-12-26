import {
  Check,
  Ellipsis,
  EyeOff,
  FileInput,
  FolderMinus,
  Lock,
  Plug,
  Power,
  Share,
  Trash2,
} from "lucide-react";
import type { LoginItem, Summary } from "../api";
import { usePopover } from "../usePopover";

interface Props {
  /** The project that is open, if any. */
  project: Summary | null;
  /** False when nothing is saved, so there is nothing to export or to lock. */
  hasProjects: boolean;
  loginItem: LoginItem | null;
  onExport: () => void;
  onImport: () => void;
  onEditors: () => void;
  onExclude: () => void;
  onDelete: () => void;
  onExcluded: () => void;
  onLoginItem: (on: boolean) => void;
  onLock: () => void;
}

export default function Toolbar(props: Props) {
  const { project, hasProjects, loginItem, onExport, onImport, onEditors } = props;
  const { onExclude, onDelete, onExcluded, onLoginItem, onLock } = props;
  const { open, setOpen, root, toggle } = usePopover();
  const choose = (action: () => void) => () => {
    setOpen(false);
    action();
  };
  const canExclude = project?.onDisk && !project.excluded;
  const canDelete = project && !project.watched;
  return (
    <>
      {hasProjects && (
        <button className="button" onClick={onExport}>
          <Share />
          Export
        </button>
      )}
      <div className="more" ref={root}>
        <button
          ref={toggle}
          className="icon-button"
          aria-label="More"
          title="More"
          aria-expanded={open}
          aria-controls="more-actions"
          onClick={() => setOpen(!open)}
        >
          <Ellipsis />
        </button>
        {open && (
          <div className="popover actions" id="more-actions">
            {canExclude && (
              <button onClick={choose(onExclude)}>
                <EyeOff />
                Exclude This Project…
              </button>
            )}
            {canDelete && (
              <button onClick={choose(onDelete)}>
                <Trash2 />
                Delete This Project…
              </button>
            )}
            {(canExclude || canDelete) && <hr />}
            <button onClick={choose(onEditors)}>
              <Plug />
              Connect Editors…
            </button>
            <button onClick={choose(onExcluded)}>
              <FolderMinus />
              Excluded Folders…
            </button>
            <button onClick={choose(onImport)}>
              <FileInput />
              Import…
            </button>
            {loginItem && loginItem !== "unavailable" && (
              <button
                aria-pressed={loginItem === "on"}
                onClick={choose(() => onLoginItem(loginItem !== "on"))}
              >
                <Power />
                Open at Login
                {loginItem === "on" && <Check className="lucide mark" />}
              </button>
            )}
            {hasProjects && (
              <>
                <hr />
                <button onClick={choose(onLock)}>
                  <Lock />
                  Lock Now
                </button>
              </>
            )}
          </div>
        )}
      </div>
    </>
  );
}
