import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as api from "./api";
import { AutoUnlock } from "./autoUnlock";
import EditorsSheet from "./components/EditorsSheet";
import ExcludedSheet from "./components/ExcludedSheet";
import ExcludeSheet from "./components/ExcludeSheet";
import ExportSheet from "./components/ExportSheet";
import FirstRun from "./components/FirstRun";
import Locked from "./components/Locked";
import OpenExportSheet from "./components/OpenExportSheet";
import ProjectDetail from "./components/ProjectDetail";
import ProjectList from "./components/ProjectList";
import Sidebar from "./components/Sidebar";
import Toast, { type Message } from "./components/Toast";
import Toolbar from "./components/Toolbar";
import { filters, list, search, searchWords, type Filter } from "./format";

type SheetName = "export" | "open-export" | "editors" | "exclude" | "excluded";

const ACTIVITY = ["pointerdown", "pointermove", "wheel", "keydown"];
const ACTIVITY_EVERY = 20_000;

export default function App() {
  const [overview, setOverview] = useState<api.Overview | null>(null);
  const [locked, setLocked] = useState(false);
  const [lockProblem, setLockProblem] = useState<string | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [message, setMessage] = useState<Message | null>(null);
  const [scanning, setScanning] = useState(false);
  const [filter, setFilter] = useState<Filter>("all");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<number | null>(null);
  const [sheet, setSheet] = useState<SheetName | null>(null);
  /** Goes up with every change on disk, so open details know to load again. */
  const [revision, setRevision] = useState(0);
  const latest = useRef(0);

  /** Loads everything again, or finds out that the app is locked. */
  const refresh = useCallback(async () => {
    const request = ++latest.current;
    const isCurrent = () => request === latest.current;
    try {
      const next = await api.getOverview();
      if (!isCurrent()) return;
      setFatal(null);
      setLocked(next === null);
      setOverview(next);
      if (next) return setRevision((n) => n + 1);
      setSheet(null);
      setMessage(null);
      setQuery("");
    } catch (error) {
      if (isCurrent()) setFatal(String(error));
    }
  }, []);

  const [auto] = useState(
    () =>
      new AutoUnlock(async () => {
        setLockProblem(null);
        try {
          if (await api.unlock()) await refresh();
        } catch (error) {
          setLockProblem(String(error));
        }
      }),
  );
  const unlock = useCallback(() => auto.ask(), [auto]);

  useEffect(() => {
    void refresh();
    void unlock();
    const stops = [
      api.on("projects-changed", refresh),
      api.on("editors-changed", refresh),
      api.on("locked", () => {
        auto.locked();
        void refresh();
      }),
      api.on("window-reopened", unlock),
      api.on("scan-started", () => setScanning(true)),
      api.on("show-project", (id) => {
        setSelected(id);
        setFilter("all");
        setQuery("");
      }),
    ];
    // macOS puts hidden windows to sleep, so catch up when this one is back in view.
    const onVisibility = () => void (document.hidden || refresh());
    document.addEventListener("visibilitychange", onVisibility);
    let reported = 0;
    const onLeave = () => auto.left();
    const onFocus = () => auto.present();
    window.addEventListener("blur", onLeave);
    window.addEventListener("focus", onFocus);
    const onActivity = () => {
      // The mouse can also pass over this window while another app is in front.
      if (document.hasFocus()) auto.present();
      if (Date.now() - reported < ACTIVITY_EVERY) return;
      reported = Date.now();
      void api.noteActivity();
    };
    for (const event of ACTIVITY) document.addEventListener(event, onActivity, { passive: true });
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("blur", onLeave);
      window.removeEventListener("focus", onFocus);
      for (const event of ACTIVITY) document.removeEventListener(event, onActivity);
      for (const stop of stops) stop();
    };
  }, [auto, refresh, unlock]);

  const tell = (text: string, kind: Message["kind"] = "done") =>
    setMessage((last) => ({ id: (last?.id ?? 0) + 1, text, kind }));

  const run = async (action: () => Promise<void>) => {
    setMessage(null);
    try {
      await action();
    } catch (error) {
      tell(String(error), "error");
    } finally {
      setScanning(false);
    }
  };
  const addFolder = () => run(() => api.addFolder().then(refresh));
  const removeFolder = (path: string) => run(() => api.removeFolder(path).then(refresh));
  const allowEmpty = (value: api.ValueRef, allow: boolean) =>
    run(() => api.setAllowedEmpty(value, allow).then(refresh));
  const restore = (id: number) =>
    run(async () => {
      const files = await api.restore(id);
      await refresh();
      tell(`Restored ${list(files)}`);
    });
  const lock = () => {
    auto.lockingByHand();
    void run(api.lock);
  };
  const include = (path: string) => run(() => api.includeFolder(path).then(refresh));
  const copy = (value: api.ValueRef) =>
    run(async () => {
      await api.copyValue(value);
      tell(`Copied ${value.key}. The clipboard is cleared in a minute.`);
    });

  const copyFile = (id: number, file: api.EnvFile) =>
    run(async () => {
      await api.copyFile(id, file.path);
      tell(`Copied everything in ${file.keySource ?? file.path}. The clipboard is cleared in a minute.`);
    });

  const words = useMemo(() => searchWords(query), [query]);
  const matches = search(overview?.projects.filter(filters[filter].test) ?? [], words);
  const current = (matches.find((m) => m.project.id === selected) ?? matches[0])?.project ?? null;
  const currentId = current?.id ?? null;
  // Pin the first project once shown, so an edit elsewhere can't swap it out while it's being read.
  useEffect(() => {
    if (currentId !== null) setSelected(currentId);
  }, [currentId]);

  if (fatal) {
    return (
      <main className="centered">
        <div className="drag-strip" data-tauri-drag-region />
        <h1>Your env files can’t be opened</h1>
        <p>{fatal}</p>
      </main>
    );
  }
  if (locked) return <Locked failure={lockProblem} onUnlock={unlock} />;
  if (!overview) return <div className="drag-strip" data-tauri-drag-region />;

  const toast = message && (
    <Toast key={message.id} message={message} onDismiss={() => setMessage(null)} />
  );

  const closeSheet = () => setSheet(null);
  const editorsSheet = sheet === "editors" && (
    <EditorsSheet revision={revision} onClose={closeSheet} onDone={refresh} />
  );

  if (overview.folders.length === 0 && overview.projects.length === 0) {
    return (
      <>
        <FirstRun scanning={scanning} onChoose={addFolder} onEditors={() => setSheet("editors")} />
        {editorsSheet}
        {toast}
      </>
    );
  }

  return (
    <div className="window">
      <Sidebar
        overview={overview}
        filter={filter}
        scanning={scanning}
        onFilter={setFilter}
        onAddFolder={addFolder}
        onRemoveFolder={removeFolder}
        onEditors={() => setSheet("editors")}
      />
      <ProjectList
        title={filters[filter].title}
        matches={matches}
        query={query}
        selected={currentId}
        onQuery={setQuery}
        onSelect={setSelected}
      />
      <main className="detail">
        <div className="toolbar" data-tauri-drag-region>
          {overview.projects.length > 0 && (
            <Toolbar
              project={current}
              onExport={() => setSheet("export")}
              onOpenExport={() => setSheet("open-export")}
              onEditors={() => setSheet("editors")}
              onExclude={() => setSheet("exclude")}
              onExcluded={() => setSheet("excluded")}
              onLock={lock}
            />
          )}
        </div>
        {currentId !== null ? (
          <ProjectDetail
            key={currentId}
            id={currentId}
            revision={revision}
            words={words}
            run={run}
            onChanged={async (message) => {
              await refresh();
              tell(message);
            }}
            onTell={tell}
            onCopy={copy}
            onCopyFile={copyFile}
            onAllowEmpty={allowEmpty}
            onRestore={restore}
            onExcluded={() => setSheet("excluded")}
          />
        ) : words.length > 0 ? (
          <div className="empty">
            <h2>Nothing found</h2>
            <p>
              No project or key in {filters[filter].title} matches “{query.trim()}”. Values aren’t
              searched.
            </p>
          </div>
        ) : (
          overview.projects.length === 0 && (
            <div className="empty">
              <h2>No env files found yet</h2>
              <p>
                Clone or create a project in {overview.folders[0]?.label} with any editor. It shows up
                here as soon as it has a .env or .env.example.
              </p>
            </div>
          )
        )}
      </main>
      {sheet === "export" && (
        <ExportSheet
          project={current}
          total={overview.projects.length}
          onClose={closeSheet}
          onSaved={tell}
        />
      )}
      {sheet === "open-export" && <OpenExportSheet onClose={closeSheet} onSaved={tell} />}
      {sheet === "exclude" && current && (
        <ExcludeSheet project={current} onClose={closeSheet} onDone={refresh} />
      )}
      {sheet === "excluded" && (
        <ExcludedSheet
          folders={overview.excluded}
          onAdd={() => run(() => api.excludeFolder().then(refresh))}
          onRemove={include}
          onClose={closeSheet}
        />
      )}
      {editorsSheet}
      {toast}
    </div>
  );
}
