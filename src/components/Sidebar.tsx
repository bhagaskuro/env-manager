import type { ReactNode } from "react";
import { CircleAlert, FolderX, GitBranch, Laptop, LayoutGrid, type LucideIcon } from "lucide-react";
import type { Overview } from "../api";
import { filters, type Filter } from "../format";
import WatchedFolders from "./WatchedFolders";

interface Props {
  overview: Overview;
  filter: Filter;
  scanning: boolean;
  onFilter: (filter: Filter) => void;
  onAddFolder: () => void;
  onRemoveFolder: (path: string) => void;
  onEditors: () => void;
  /** An offer above the folders, if there is one. */
  children: ReactNode;
}

const TILES: [Filter, LucideIcon][] = [
  ["all", LayoutGrid],
  ["missing", CircleAlert],
  ["gone", FolderX],
];
const HOSTS: [Filter, LucideIcon][] = [
  ["github", GitBranch],
  ["gitlab", GitBranch],
  ["other", GitBranch],
  ["none", Laptop],
];

export default function Sidebar({ overview, filter, onFilter, children, ...folders }: Props) {
  const total = (id: Filter) => overview.projects.filter(filters[id].test).length;
  const item = (className: string, id: Filter, Icon: LucideIcon) => (
    <button
      key={id}
      className={className}
      aria-current={filter === id ? "true" : undefined}
      onClick={() => onFilter(id)}
    >
      <Icon />
      <span className="label">{filters[id].title}</span>
      <span className="count">{total(id)}</span>
    </button>
  );

  return (
    <nav className="sidebar" aria-label="Projects">
      <div className="sidebar-top" data-tauri-drag-region />
      <div className="tiles">{TILES.map(([id, Icon]) => item("tile", id, Icon))}</div>
      <h2>Repositories</h2>
      {HOSTS.filter(([id]) => id !== "other" || total(id) > 0).map(([id, Icon]) =>
        item("host", id, Icon),
      )}
      {children}
      <WatchedFolders overview={overview} {...folders} />
    </nav>
  );
}
