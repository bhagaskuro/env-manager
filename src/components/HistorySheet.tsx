import { useEffect, useState } from "react";
import * as api from "../api";
import { count, longDate } from "../format";
import KeyRow from "./KeyRow";
import Sheet from "./Sheet";

interface Props {
  id: number;
  file: string;
  revision: number;
  onCopy: (value: api.ValueRef) => void;
  onClose: () => void;
}

const KINDS = { added: "Added", changed: "Changed", removed: "Removed" };

export default function HistorySheet({ id, file, revision, onCopy, onClose }: Props) {
  const [entries, setEntries] = useState<api.HistoryEntry[] | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    api.getHistory(id, file).then(
      (history) => {
        if (!current) return;
        setEntries(history);
        setFailure(null);
      },
      (error) => current && setFailure(String(error)),
    );
    return () => {
      current = false;
    };
  }, [id, file, revision]);

  return (
    <Sheet wide title={`History of ${file}`} onClose={onClose}>
      <p>Changed and removed keys show the value from before that change.</p>
      {failure && (
        <p className="failure" role="alert">
          {failure}
        </p>
      )}
      <ol className="history" tabIndex={0} aria-label="Versions, newest first">
        {entries?.map((entry, index) => (
          <li key={entry.before ?? "first"}>
            <h3>
              {longDate(entry.at)}
              {index === 0 && <span> Current version</span>}
            </h3>
            <div className="card">
              {entry.changes.length === 0 && (
                <p className="blank">
                  {entry.before === null
                    ? `Oldest saved version, with ${count(entry.keys, "key")}`
                    : "Only comments, order or spacing changed"}
                </p>
              )}
              {entry.changes.map(({ key, kind }) => {
                const value = { id, file, key, version: entry.before };
                return (
                  <KeyRow
                    key={key}
                    tag={KINDS[kind]}
                    entry={{ key, state: kind === "added" ? "new" : "set", value: null }}
                    revision={0}
                    reveal={() => api.revealValue(value)}
                    onCopy={() => onCopy(value)}
                  />
                );
              })}
            </div>
          </li>
        ))}
      </ol>
      <footer>
        <button className="button primary" onClick={onClose}>
          Done
        </button>
      </footer>
    </Sheet>
  );
}
