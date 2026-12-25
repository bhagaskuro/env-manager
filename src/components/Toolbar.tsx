import { Ellipsis, EyeOff, FileLock, FolderMinus, Lock, Plug, Share } from "lucide-react";
import type { Summary } from "../api";
import { usePopover } from "../usePopover";

interface Props {
  /** The project that is open, if any. */
  project: Summary | null;
  onExport: () => void;
  onOpenExport: () => void;
  onEditors: () => void;
  onExclude: () => void;
  onExcluded: () => void;
  onLock: () => void;
}

export default function Toolbar(props: Props) {
  const { project, onExport, onOpenExport, onEditors, onExclude, onExcluded, onLock } = props;
  const { open, setOpen, root, toggle } = usePopover();
  const choose = (action: () => void) => () => {
    setOpen(false);
    action();
  };
  return (
    <>
      <button className="button" onClick={onExport}>
        <Share />
        Export
      </button>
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
            {project && !project.excluded && (
              <>
                <button onClick={choose(onExclude)}>
                  <EyeOff />
                  Exclude This Project…
                </button>
                <hr />
              </>
            )}
            <button onClick={choose(onEditors)}>
              <Plug />
              Connect Editors…
            </button>
            <button onClick={choose(onExcluded)}>
              <FolderMinus />
              Excluded Folders…
            </button>
            <button onClick={choose(onOpenExport)}>
              <FileLock />
              Open Encrypted Export…
            </button>
            <hr />
            <button onClick={choose(onLock)}>
              <Lock />
              Lock Now
            </button>
          </div>
        )}
      </div>
    </>
  );
}
