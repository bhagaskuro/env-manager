import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import type { Detail, Editor, EnvFile, EnvKey, Folder, HistoryEntry, LoginItem, Overview } from "../api";

/**
 * Made-up projects for a plain browser. Add `?empty` for the first run, `?locked` for the
 * lock or `?plain` to import a file without a passphrase. */
export function useSampleData() {
  const options = new URLSearchParams(location.search);
  const empty = options.has("empty");
  let locked = options.has("locked");
  let asked = 0;
  let folders: Folder[] = empty ? [] : [{ path: "/Users/me/Projects", label: "~/Projects" }];
  let projects = empty ? [] : sample();
  let excluded: Folder[] = [];
  let editors = sampleEditors();
  const texts = new Map<string, string>();
  const kept = new Map<string, string>([["Staging", "# Made-up values\nAPI_KEY=typed-but-not-saved\n"]]);
  let loginItem: LoginItem = "off";

  mockIPC(
    async (command, args) => {
      const { id, file, files, key, path, allow, passphrase, forget, apps, name, text, on } = (args ?? {}) as Record<
        string,
        never
      >;
      const change = (update: (project: Detail) => void) => {
        projects = structuredClone(projects);
        update(projects.find((p) => p.id === id)!);
      };
      switch (command) {
        case "unlock":
          // The app asks by itself when it starts. That acts like a cancel, so the lock screen
          // stays up.
          if (!locked || asked++ === 0) return false;
          locked = false;
          return true;
        case "lock":
          locked = true;
          return emit("locked");
        case "history":
          return history();
        case "set_allowed_empty": {
          const project = projects.find((p) => p.id === id)!;
          const entry = project.files.find((f) => f.path === file)!.keys.find((k) => k.key === key)!;
          entry.state = allow ? "allowed" : "missing";
          project.missing += allow ? -1 : 1;
          projects = structuredClone(projects);
          return;
        }
        case "duplicate_file":
          if ((name as string).startsWith(".")) {
            throw "Give the copy a plain name, like Production. It can’t start with a dot or contain a slash or colon.";
          }
          change((project) => {
            const from = project.files.find((f) => f.path === file)!;
            const keys = from.keys.map((k) => ({ ...k, state: k.state === "set" ? k.state : "empty" }) as EnvKey);
            project.files.push({ ...from, path: name, keySource: null, present: false, earlierVersions: 0, copy: true, keys });
          });
          return name;
        case "reveal_file": {
          const { keys } = projects.find((p) => p.id === id)!.files.find((f) => f.path === file)!;
          const line = (k: EnvKey) => `${k.key}=${k.state === "set" ? "sample" : ""}`;
          return texts.get(file) ?? `# Made-up values\n${keys.map(line).join("\n")}\n`;
        }
        case "reveal_draft":
          return kept.get(file) ?? null;
        case "save_draft":
          if (text === null) kept.delete(file);
          else kept.set(file, text);
          return;
        case "save_copy":
          texts.set(file, text);
          kept.delete(file);
          change((project) => {
            const copy = project.files.find((f) => f.path === file)!;
            const pairs = [...(text as string).matchAll(/^([\w.-]+)=(.*)$/gm)];
            copy.keys = pairs.map(([, k, v]) => ({ key: k, state: v ? "set" : "empty", value: null }));
            copy.earlierVersions++;
            copy.unsaved = false;
          });
          return;
        case "delete_files": {
          const gone = files as string[];
          change((project) => {
            project.files = project.files.filter((f) => !gone.includes(f.path));
            project.restore = null;
          });
          projects = projects.filter((p) => p.files.length > 0 || p.restore);
          return;
        }
        case "delete_project":
          projects = projects.filter((p) => p.id !== id);
          return;
        case "login_item":
          return loginItem;
        case "set_login_item":
          return (loginItem = on ? "on" : "off");
        case "export_file":
          return "~/Desktop/storefront-api-production.env";
        case "export_env":
          return "~/Desktop/storefront-api-env.json";
        case "pick_export":
          return { name: "environment-manager-export.json", encrypted: !options.has("plain") };
        case "import_export":
          if (passphrase === "wrong") {
            throw "That passphrase doesn’t open this file, or the file is damaged.";
          }
          projects = sample();
          return { projects: projects.length, files: 7, kept: 1 };
        case "decrypt_export":
          if (passphrase === "wrong") {
            throw "That passphrase doesn’t open this file, or the file is damaged.";
          }
          return "~/Desktop/storefront-api-env-readable.json";
        case "overview":
          if (locked) return null;
          return {
            folders,
            projects,
            excluded,
            outside: projects.length > 0 ? 1 : 0,
            connectedEditors: editors.filter((e) => e.connected).map((e) => e.name),
            waitingEditors: editors.filter((e) => e.access === "waiting").map((e) => e.name),
          } satisfies Overview;
        case "editors":
          return editors;
        case "connect_editors":
          await new Promise((done) => setTimeout(done, 600));
          editors = editors.map((e) => {
            const allowed = (apps as string[]).includes(e.app);
            return { ...e, access: allowed ? "allowed" : e.access && "refused", connected: allowed };
          });
          return;
        case "restore": {
          let files: string[] = [];
          change((project) => {
            files = project.restore!.files;
            project.restore = null;
            for (const file of project.files) file.present = true;
          });
          return files;
        }
        case "exclude_project": {
          const folder = projects.find((p) => p.id === id)!.folder;
          excluded = [...excluded, { path: folder, label: folder }];
          change((project) => {
            project.excluded = true;
            project.watched = false;
          });
          if (forget) projects = projects.filter((p) => p.id !== id);
          return;
        }
        case "exclude_folder":
          excluded = [...excluded, { path: "/Users/me/Projects/clients", label: "~/Projects/clients" }];
          return;
        case "include_folder":
          excluded = excluded.filter((f) => f.path !== path);
          projects = projects.map((p) => (p.folder === path ? { ...p, excluded: false, watched: p.onDisk } : p));
          return;
        case "project":
          return projects.find((p) => p.id === id);
        case "reveal_value":
          return key === "DATABASE_URL" ? "postgres://app:devpass@localhost:5432/shop" : `sample-${file}`;
        case "add_folder":
          await emit("scan-started");
          await new Promise((done) => setTimeout(done, 600));
          folders = [{ path: "/Users/me/Projects", label: "~/Projects" }];
          projects = sample();
          return;
        case "remove_folder":
          folders = folders.filter((f) => f.path !== path);
          return;
        case "open_repository":
          throw "This is sample data, so there is no repository to open.";
      }
    },
    { shouldMockEvents: true },
  );
}

function history(): HistoryEntry[] {
  const hoursAgo = (hours: number) => Date.now() - hours * 60 * 60 * 1000;
  return [
    {
      at: hoursAgo(0.2),
      before: 3,
      changes: [
        { key: "DATABASE_URL", kind: "changed" },
        { key: "OLD_PAYMENT_PROVIDER_SECRET", kind: "removed" },
        { key: "S3_BUCKET", kind: "added" },
      ],
      keys: 7,
    },
    { at: hoursAgo(26), before: 2, changes: [], keys: 7 },
    { at: hoursAgo(400), before: 1, changes: [{ key: "JWT_SECRET", kind: "changed" }], keys: 7 },
    { at: hoursAgo(420), before: null, changes: [], keys: 7 },
  ];
}

function sampleEditors(): Editor[] {
  const editor = (name: string, more: Partial<Editor> = {}): Editor => ({
    app: `/Applications/${name}.app`,
    name,
    extension: true,
    access: null,
    connected: false,
    ...more,
  });
  return [
    editor("Antigravity IDE"),
    editor("Cursor", { access: "waiting" }),
    editor("Visual Studio Code", { access: "allowed", connected: true }),
    editor("Android Studio", { extension: false }),
    editor("Xcode", { extension: false }),
  ];
}

function sample(): Detail[] {
  const hour = 60 * 60 * 1000;
  const set = (...names: string[]) => names.map((key): EnvKey => ({ key, state: "set", value: null }));
  const need = (...names: string[]) =>
    names.map((key): EnvKey => ({ key, state: "missing", value: null }));
  const file = (path: string, keys: EnvKey[], more: Partial<EnvFile> = {}): EnvFile => ({
    path,
    present: true,
    keySource: null,
    earlierVersions: path === ".env" ? 3 : 0,
    copy: false,
    unsaved: false,
    keys,
    ...more,
  });
  const project = (id: number, name: string, repo: string | null, age: number, files: EnvFile[]) => ({
    id,
    name,
    location: repo ? repo.slice(0, repo.lastIndexOf("/")) : `~/Projects/${name}`,
    host: repo?.startsWith("github") ? "github" : repo ? "gitlab" : "none",
    updatedAt: Date.now() - age * hour,
    onDisk: true,
    excluded: false,
    watched: true,
    restore: null,
    missing: files.flatMap((f) => f.keys).filter((k) => k.state === "missing").length,
    repository: repo,
    folder: `~/Projects/${name}`,
    keys: files.flatMap((f) => f.keys).map((k) => k.key),
    files,
  }) satisfies Detail as Detail;

  return [
    project(2, "storefront-api", "github.com/acme/storefront-api", 0.2, [
      file(".env", [
        ...set("NODE_ENV", "PORT", "DATABASE_URL", "REDIS_URL", "JWT_SECRET", "S3_BUCKET"),
        { key: "SENTRY_DSN", state: "empty", value: null },
      ]),
      file(".env.local", set("DEBUG", "DATABASE_URL")),
      file(".env.production", set("DATABASE_URL", "JWT_SECRET")),
    ]),
    project(3, "payments-worker", "gitlab.com/acme/payments-worker", 26, [
      file(
        ".env",
        [
          ...need("STRIPE_SECRET_KEY", "WEBHOOK_SECRET", "A_VERY_LONG_KEY_NAME_THAT_HAS_TO_WRAP"),
          { key: "PORT", state: "set", value: "4000" },
        ],
        { present: false, keySource: ".env.example" },
      ),
    ]),
    {
      ...project(4, "inventory-sync", "gitlab.com/acme/inventory-sync", 72, [
        file(".env", set("API_KEY")),
        file("Staging", set("API_KEY"), { present: false, copy: true, unsaved: true }),
      ]),
      onDisk: false,
      watched: false,
    },
    {
      ...project(5, "notes-cli", null, 300, [file(".env", set("TOKEN"), { present: false })]),
      restore: { files: [".env"], values: 1, updatedAt: Date.now() - 300 * hour, from: null },
    },
    {
      ...project(7, "storefront-second-clone", "github.com/acme/storefront-api", 0, []),
      updatedAt: 0,
      restore: {
        files: [".env", ".env.local"],
        values: 8,
        updatedAt: Date.now() - 0.2 * hour,
        from: "~/Projects/storefront-api",
      },
    },
    project(6, "a-project-with-a-remarkably-long-name", "github.com/acme/long", 9000, [file(".env", [])]),
  ];
}
