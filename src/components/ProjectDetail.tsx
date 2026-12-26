import { useEffect, useState } from "react";
import { ChevronRight, ExternalLink, FolderInput, FolderOpen } from "lucide-react";
import * as api from "../api";
import { drafts } from "../drafts";
import { count, foundKeys, list, longDate, monogram } from "../format";
import { system } from "../platform";
import DeleteSheet from "./DeleteSheet";
import DuplicateSheet from "./DuplicateSheet";
import EnvFileCard from "./EnvFileCard";
import HistorySheet from "./HistorySheet";

interface Props {
  id: number;
  revision: number;
  /** Searched words. Keys that match stand out, and the first file with one opens. */
  words: string[];
  run: (action: () => Promise<void>) => void;
  onChanged: (message: string) => Promise<void>;
  onTell: (message: string) => void;
  onCopy: (value: api.ValueRef) => void;
  onCopyFile: (id: number, file: api.EnvFile) => void;
  onAllowEmpty: (value: api.ValueRef, allow: boolean) => void;
  onRestore: (id: number) => void;
  onExcluded: () => void;
}

type OpenSheet = { name: "history" | "duplicate"; file: api.EnvFile } | { name: "delete"; files: string[] };

export default function ProjectDetail(props: Props) {
  const { id, revision, words, run, onChanged, onTell } = props;
  const { onCopy, onCopyFile, onAllowEmpty, onRestore, onExcluded } = props;
  const [project, setProject] = useState<api.Detail | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [path, setPath] = useState<string | null>(null);
  const [sheet, setSheet] = useState<OpenSheet | null>(null);

  useEffect(() => setPath(null), [words]);

  useEffect(() => {
    let current = true;
    api.getProject(id).then(
      (detail) => {
        if (!current) return;
        setProject(detail);
        setFailure(null);
      },
      (error) => current && setFailure(String(error)),
    );
    return () => {
      current = false;
    };
  }, [id, revision]);

  if (failure) return <p className="empty">{failure}</p>;
  if (!project) return null;

  const closeSheet = () => setSheet(null);
  const found = foundKeys(project, words);
  const isFound = (entry: api.EnvKey) => found.includes(entry.key);
  /** Nothing for a clone without any env file. */
  const file: api.EnvFile | undefined =
    project.files.find((f) => f.path === path) ??
    project.files.find((f) => f.keys.some(isFound)) ??
    project.files[0];

  return (
    <div className="detail-body">
      <header className="project-header">
        <span className="monogram" aria-hidden="true">
          {monogram(project.name)}
        </span>
        <div>
          <h1>{project.name}</h1>
          <p>
            {!project.onDisk
              ? `This folder is no longer on your ${system.computer}. Its env files are still saved here.`
              : file
                ? `Updated ${longDate(project.updatedAt)}`
                : "No env files yet"}
          </p>
        </div>
      </header>

      {project.files.length > 1 && (
        <div className="tabs" role="group" aria-label="Env files">
          {project.files.map((f) => (
            <button key={f.path} aria-pressed={f === file} onClick={() => setPath(f.path)}>
              {f.path} <span>{drafts.isUnsaved(id, f) ? "Unsaved" : f.keys.length}</span>
            </button>
          ))}
        </div>
      )}

      {project.excluded && (
        <div className="notice">
          <div>
            <strong>This folder is excluded</strong>
            <p>
              {file
                ? "Environment Manager no longer reads it. What was saved before stays here."
                : "Environment Manager no longer reads it."}
            </p>
          </div>
          <button className="button" onClick={onExcluded}>
            Show Excluded Folders
          </button>
        </div>
      )}
      {project.restore && (
        <RestoreNotice
          restore={project.restore}
          onRestore={() => onRestore(project.id)}
          onDelete={(files) => setSheet({ name: "delete", files })}
        />
      )}
      {file && !project.excluded && <FileNotice project={project} file={file} />}

      {file && (
        <EnvFileCard
          key={file.path}
          project={project}
          file={file}
          revision={revision}
          isFound={isFound}
          run={run}
          onChanged={onChanged}
          onTell={onTell}
          onCopy={onCopy}
          onCopyFile={onCopyFile}
          onAllowEmpty={onAllowEmpty}
          onDuplicate={() => setSheet({ name: "duplicate", file })}
          onDelete={() => setSheet({ name: "delete", files: [file.path] })}
        />
      )}

      <dl className="card">
        <div className="row">
          <dt>Repository</dt>
          <dd>{project.repository ?? "No remote"}</dd>
          {project.repository && (
            <button
              className="icon-button"
              aria-label="Open repository in browser"
              title="Open in browser"
              onClick={() => run(() => api.openRepository(project.id))}
            >
              <ExternalLink />
            </button>
          )}
        </div>
        <div className="row">
          <dt>Folder</dt>
          <dd>{project.folder}</dd>
          {project.onDisk && (
            <button
              className="icon-button"
              aria-label={`Show folder in ${system.files}`}
              title={`Show in ${system.files}`}
              onClick={() => run(() => api.showInFolder(project.id))}
            >
              <FolderOpen />
            </button>
          )}
        </div>
        {file && (
          <div className="row">
            <dt>History</dt>
            <dd>
              {file.earlierVersions === 0
                ? `No earlier versions of ${file.path}`
                : `${count(file.earlierVersions, "earlier version")} of ${file.path}`}
            </dd>
            {file.earlierVersions > 0 && (
              <button
                className="icon-button"
                aria-label={`Show history of ${file.path}`}
                title="Show history"
                onClick={() => setSheet({ name: "history", file })}
              >
                <ChevronRight />
              </button>
            )}
          </div>
        )}
      </dl>

      {sheet?.name === "history" && (
        <HistorySheet
          id={project.id}
          file={sheet.file.path}
          revision={revision}
          onCopy={onCopy}
          onClose={closeSheet}
        />
      )}
      {sheet?.name === "duplicate" && (
        <DuplicateSheet
          project={project}
          file={sheet.file}
          onClose={closeSheet}
          onDone={(copy) => {
            setPath(copy);
            void onChanged(`Made ${copy}. Choose Edit to change its values.`);
          }}
        />
      )}
      {sheet?.name === "delete" && (
        <DeleteSheet
          title={`Delete ${sheet.files.length > 1 ? "these env files" : sheet.files[0]}?`}
          onClose={closeSheet}
          onDelete={async () => {
            await api.deleteFiles(project.id, sheet.files);
            drafts.forget(project.id, sheet.files);
            setPath(null);
            void onChanged(`Deleted ${list(sheet.files)}`);
          }}
        >
          {project.files.some((f) => f.copy && sheet.files.includes(f.path))
            ? "Its values and history are saved only in Environment Manager, so this can’t be undone. The env files in the project folder aren’t touched."
            : `${list(sheet.files)} ${sheet.files.length > 1 ? "aren’t" : "isn’t"} in the project folder any more. This deletes the saved values with their history, and can’t be undone.`}
        </DeleteSheet>
      )}
    </div>
  );
}

interface RestoreProps {
  restore: api.Restorable;
  onRestore: () => void;
  onDelete: (files: string[]) => void;
}

function RestoreNotice({ restore, onRestore, onDelete }: RestoreProps) {
  const { files, values, updatedAt, from } = restore;
  const one = files.length === 1;
  const what = one ? files[0] : `${files.length} env files`;
  const saved = `${count(values, "value")}, last changed ${longDate(updatedAt)}.`;
  return (
    <div className="notice restore">
      <div>
        <strong>{one ? `${what} isn’t in the folder` : `${what} aren’t in the folder`}</strong>
        <p>
          {from
            ? `Your clone in ${from} has ${one ? "it" : "them"}, with ${saved}`
            : `${one ? "It’s" : "They’re"} saved here with ${saved}`}
        </p>
      </div>
      {/* Files from another clone are that project's to delete. */}
      {!from && (
        <button className="button" title={files.join(", ")} onClick={() => onDelete(files)}>
          Delete…
        </button>
      )}
      <button className="button primary" title={files.join(", ")} onClick={onRestore}>
        <FolderInput />
        Write to Folder
      </button>
    </div>
  );
}

/** Says what is wrong with one env file, if anything. */
function FileNotice({ project, file }: { project: api.Detail; file: api.EnvFile }) {
  const { path, present, keySource, keys } = file;
  const missing = keys.filter((k) => k.state === "missing").length;
  // Writing the saved file fixes this better than typing values.
  if (file.copy || project.restore?.files.includes(path)) return null;

  let title: string;
  let text: string;
  if (missing > 0) {
    const where = keySource ? `Keys come from ${keySource}. Create` : "Fill in";
    title = `${missing} of ${keys.length} keys ${missing === 1 ? "needs" : "need"} a value`;
    text = `${where} ${path} in your editor, or allow a key to stay empty if it’s optional.`;
  } else if (present || !project.onDisk) {
    return null;
  } else if (keySource) {
    title = `This folder has no ${path} yet`;
    text = `Keys and defaults come from ${keySource}.`;
  } else {
    title = `${path} is not in the folder`;
    text = "The values below are the last ones saved.";
  }
  return (
    <div className="notice">
      <div>
        <strong>{title}</strong>
        <p>{text}</p>
      </div>
    </div>
  );
}
