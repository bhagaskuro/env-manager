import { Fragment, useEffect, useState } from "react";
import { Copy, Eye, EyeOff } from "lucide-react";
import type { EnvKey } from "../api";

interface Props {
  /** `new` is for history: a key that had no value before. */
  entry: Omit<EnvKey, "state"> & { state: EnvKey["state"] | "new" };
  tag?: string;
  found?: boolean;
  revision: number;
  reveal: () => Promise<string>;
  onCopy: () => void;
  onAllowEmpty?: (allow: boolean) => void;
}

const NOTES = {
  set: null,
  missing: "No value yet",
  allowed: "Allowed to be empty",
  empty: "Empty",
  new: "No earlier value",
};

/** Lets a long key wrap after an underscore instead of in the middle of a word. */
const breakable = (key: string) =>
  key.split(/(?<=_)/).map((part, i) => (
    <Fragment key={i}>
      {i > 0 && <wbr />}
      {part}
    </Fragment>
  ));

export default function KeyRow({ entry, tag, found, revision, reveal, onCopy, onAllowEmpty }: Props) {
  const [shown, setShown] = useState(false);
  const [value, setValue] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const hasValue = entry.state === "set";
  const canReveal = hasValue && entry.value === null;
  const note = NOTES[entry.state];
  const text = entry.value ?? value;

  // Values are only held while visible, and are read again when the file changes.
  useEffect(() => {
    if (!shown || !canReveal) {
      setValue(null);
      setFailure(null);
      return;
    }
    let current = true;
    reveal().then(
      (text) => {
        if (!current) return;
        setValue(text);
        setFailure(null);
      },
      (error) => current && setFailure(String(error)),
    );
    return () => {
      current = false;
    };
  }, [shown, canReveal, revision]);

  return (
    <div className={found ? "row found" : "row"}>
      {tag && <span className="tag">{tag}</span>}
      <code className="key">{breakable(entry.key)}</code>
      {failure ? (
        <span className="no-value">{failure}</span>
      ) : note ? (
        <span className={entry.state === "missing" ? "no-value" : "masked"}>{note}</span>
      ) : text === "" ? (
        <span className="masked">Empty</span>
      ) : text !== null ? (
        <code className="value">{text}</code>
      ) : (
        <span className="masked" aria-label="Hidden">
          ••••••••••••
        </span>
      )}
      {onAllowEmpty && (entry.state === "missing" || entry.state === "allowed") && (
        <button
          className="text-button"
          aria-label={
            entry.state === "missing" ? `Allow ${entry.key} to be empty` : `Undo for ${entry.key}`
          }
          onClick={() => onAllowEmpty(entry.state === "missing")}
        >
          {entry.state === "missing" ? "Allow Empty" : "Undo"}
        </button>
      )}
      {canReveal && (
        <button
          className="icon-button"
          aria-label={`${shown ? "Hide" : "Show"} ${entry.key}`}
          title={shown ? "Hide" : "Show"}
          onClick={() => setShown(!shown)}
        >
          {shown ? <EyeOff /> : <Eye />}
        </button>
      )}
      {hasValue && (
        <button className="icon-button" aria-label={`Copy ${entry.key}`} title="Copy" onClick={onCopy}>
          <Copy />
        </button>
      )}
    </div>
  );
}
