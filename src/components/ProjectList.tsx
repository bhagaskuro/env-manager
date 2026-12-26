import { useEffect, useRef, type KeyboardEvent } from "react";
import { Search, X } from "lucide-react";
import { count, monogram, shortDate, type Match } from "../format";
import { isShortcut } from "../platform";

interface Props {
  title: string;
  matches: Match[];
  query: string;
  selected: number | null;
  onQuery: (query: string) => void;
  onSelect: (id: number) => void;
}

const MOVES: Record<string, (index: number, last: number) => number> = {
  ArrowDown: (index, last) => Math.min(index + 1, last),
  ArrowUp: (index) => Math.max(index - 1, 0),
  Home: () => 0,
  End: (_, last) => last,
};

export default function ProjectList({ title, matches, query, selected, onQuery, onSelect }: Props) {
  const list = useRef<HTMLUListElement>(null);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    list.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (!isShortcut(event, "f") || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      input.current?.select();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);

  const onKeyDown = (event: KeyboardEvent) => {
    const move = MOVES[event.key];
    if (!move || matches.length === 0) return;
    event.preventDefault();
    const index = matches.findIndex((m) => m.project.id === selected);
    onSelect(matches[move(index, matches.length - 1)].project.id);
  };
  const onSearchKey = (event: KeyboardEvent) => {
    if (event.key === "Escape") onQuery("");
    // Home and End keep moving the text cursor.
    else if (event.key.startsWith("Arrow")) onKeyDown(event);
  };

  return (
    <section className="list">
      <header data-tauri-drag-region>
        <h1>{title}</h1>
        <p>{count(matches.length, "project")}</p>
      </header>
      <div className="input search">
        <Search />
        <input
          ref={input}
          type="text"
          role="searchbox"
          aria-label="Search projects and keys"
          placeholder="Search projects and keys"
          autoComplete="off"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          value={query}
          onChange={(event) => onQuery(event.target.value)}
          onKeyDown={onSearchKey}
        />
        {query && (
          <button
            className="icon-button"
            aria-label="Clear search"
            title="Clear"
            onClick={() => {
              onQuery("");
              input.current?.focus();
            }}
          >
            <X />
          </button>
        )}
      </div>
      <ul
        ref={list}
        role="listbox"
        aria-label={title}
        aria-activedescendant={selected === null ? undefined : `project-${selected}`}
        tabIndex={0}
        onKeyDown={onKeyDown}
      >
        {matches.map(({ project, key }) => (
          <li
            key={project.id}
            id={`project-${project.id}`}
            role="option"
            aria-selected={project.id === selected}
            onClick={() => onSelect(project.id)}
          >
            <span className="monogram" aria-hidden="true">
              {monogram(project.name)}
            </span>
            <span className="name">{project.name}</span>
            <span className="date">{project.updatedAt > 0 && shortDate(project.updatedAt)}</span>
            <span className={key ? "location key" : "location"}>{key ?? project.location}</span>
            {project.excluded ? (
              <span className="flag">Excluded</span>
            ) : !project.onDisk ? (
              <span className="flag">Not on disk</span>
            ) : (
              project.missing > 0 && <span className="flag">{project.missing} missing</span>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
