import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as api from "./api";
import { AutoUnlock } from "./autoUnlock";
import DeleteSheet from "./components/DeleteSheet";
import EditorsSheet from "./components/EditorsSheet";
import ExcludedSheet from "./components/ExcludedSheet";
import ExcludeSheet from "./components/ExcludeSheet";
import ExportSheet from "./components/ExportSheet";
import FirstRun from "./components/FirstRun";
import ImportSheet from "./components/ImportSheet";
import Locked from "./components/Locked";
import LoginOffer from "./components/LoginOffer";
import ProjectDetail from "./components/ProjectDetail";
import ProjectList from "./components/ProjectList";
import Sidebar from "./components/Sidebar";
import Toast, { type Message } from "./components/Toast";
import Toolbar from "./components/Toolbar";
import { drafts } from "./drafts";
import { filters, list, search, searchWords, type Filter } from "./format";
import { system } from "./platform";

type SheetName = "export" | "editors" | "exclude" | "excluded" | "delete";

const ACTIVITY = ["pointerdown", "pointermove", "wheel", "keydown"];
const ACTIVITY_EVERY = 20_000;
/** Set once the user has answered the offer to open at login. */
const LOGIN_ANSWERED = "login-offer-answered";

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
  const [picked, setPicked] = useState<api.PickedExport | null>(null);
  const [loginItem, setLoginItem] = useState<api.LoginItem | null>(null);
  const [loginAnswered, setLoginAnswered] = useState(() => localStorage.getItem(LOGIN_ANSWERED) !== null);
  /** Goes up with every change on disk, so open details know to load again. */
  const [revision, setRevision] = useState(0);
  const latest = useRef(0);

  /** Loads everything again, or finds out that the app is locked. */
  const refresh = useCallback(async () => {
    const request = ++latest.current;
    const isCurrent = () => request === latest.current;
    // It can also be changed in the system’s settings.
    api.getLoginItem().then(setLoginItem, () => setLoginItem(null));
    try {
      const next = await api.getOverview();
      if (!isCurrent()) return;
      setFatal(null);
      setLocked(next === null);
      setOverview(next);
      if (next) return setRevision((n) => n + 1);
      setSheet(null);
      setPicked(null);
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
  const pickExport = () =>
    run(async () => {
      const file = await api.pickExport();
      if (file) setPicked(file);
    });
  const answerLoginOffer = () => {
    localStorage.setItem(LOGIN_ANSWERED, "yes");
    setLoginAnswered(true);
  };
  const openAtLogin = (on: boolean) =>
    run(async () => {
      const now = await api.setLoginItem(on);
      setLoginItem(now);
      answerLoginOffer();
      if (now === "on") tell("Environment Manager opens at login from now on, without its window.");
      else if (on) tell(`Switch on Environment Manager in ${system.loginSettings}.`);
      else tell("Environment Manager no longer opens at login.");
    });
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

  const importSheet = picked && (
    <ImportSheet
      file={picked}
      onClose={() => setPicked(null)}
      onDone={async (message) => {
        await refresh();
        tell(message);
      }}
    />
  );

  const isNew = overview.folders.length === 0 && overview.projects.length === 0;
  if (isNew && overview.excluded.length === 0) {
    return (
      <>
        <FirstRun
          scanning={scanning}
          onChoose={addFolder}
          onEditors={() => setSheet("editors")}
          onImport={pickExport}
        />
        {editorsSheet}
        {importSheet}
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
      >
        {loginItem === "off" && !loginAnswered && (
          <LoginOffer onTurnOn={() => openAtLogin(true)} onDismiss={answerLoginOffer} />
        )}
      </Sidebar>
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
          <Toolbar
            project={current}
            hasProjects={overview.projects.length > 0}
            loginItem={loginItem}
            onExport={() => setSheet("export")}
            onImport={pickExport}
            onEditors={() => setSheet("editors")}
            onExclude={() => setSheet("exclude")}
            onDelete={() => setSheet("delete")}
            onExcluded={() => setSheet("excluded")}
            onLoginItem={openAtLogin}
            onLock={lock}
          />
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
                {overview.folders.length > 0
                  ? `Clone or create a project in ${overview.folders[0].label} with any editor. It shows up here as soon as it has a .env or .env.example.`
                  : "Choose your code folder at the bottom left. Every project in it shows up here."}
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
      {sheet === "delete" && current && (
        <DeleteSheet
          title={`Delete ${current.name}?`}
          onClose={closeSheet}
          onDelete={async () => {
            await api.deleteProject(current.id);
            drafts.forget(current.id);
            closeSheet();
            await refresh();
            tell(`Deleted ${current.name}`);
          }}
        >
          {current.onDisk
            ? "This deletes its saved env files, the copies you made here, and their history. It can’t be undone. The env files in the folder itself aren’t touched."
            : `Its folder is no longer on your ${system.computer}. This deletes its saved env files, the copies you made here, and their history. It can’t be undone. If the project comes back later, it is collected again.`}
        </DeleteSheet>
      )}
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
      {importSheet}
      {toast}
    </div>
  );
}
