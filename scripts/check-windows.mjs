// Tries out the real app on Windows with made-up projects: its window, the connection to editors
// and restoring. The workflow in .github/workflows/test.yml runs it.
//
//   node scripts/check-windows.mjs app        the debug build, with its own data and no login
//   node scripts/check-windows.mjs installer  installs, opens and removes the real app. Only for a
//                                             computer without Environment Manager on it
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const root = join(import.meta.dirname, "..");
const { connect } = createRequire(import.meta.url)("../extension/out/connection.js");
const { dataFolder, findApp } = createRequire(import.meta.url)("../extension/out/app.js");
const pictures = join(root, "check");
mkdirSync(pictures, { recursive: true });

async function until(what, check, seconds = 60) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await wait(250)) {
    const result = await check();
    if (result) return result;
  }
  throw new Error(`still waiting: ${what}`);
}

const powershell = (script) =>
  execFileSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" }).trim();

function photographScreen(name) {
  powershell(`
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $picture.Save('${join(pictures, name)}')`);
}

/** Other computers that the app, or the browser engine that draws its window, is talking to. */
function connections(pid) {
  const lines = powershell(`
    $all = Get-CimInstance Win32_Process
    $ours = @(${pid})
    do { $before = $ours.Count; $ours += $all | Where-Object { $_.ParentProcessId -in $ours -and $_.ProcessId -notin $ours } | ForEach-Object ProcessId } while ($ours.Count -gt $before)
    Get-NetTCPConnection -ErrorAction SilentlyContinue | Where-Object { $_.OwningProcess -in $ours -and $_.RemoteAddress -notin '127.0.0.1', '::1', '0.0.0.0', '::' } | ForEach-Object { "$($_.RemoteAddress):$($_.RemotePort)" }`);
  return lines.split(/\s+/).filter(Boolean);
}

/** The page inside the window, through the debugging port that only this check opens. */
async function openPage(port) {
  const target = await until("the window", async () => {
    const list = await fetch(`http://127.0.0.1:${port}/json`).then((r) => r.json(), () => []);
    return list.find((t) => t.type === "page");
  });
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((done, failed) => Object.assign(socket, { onopen: done, onerror: failed }));
  const waiting = new Map();
  let last = 0;
  socket.onmessage = ({ data }) => {
    const { id, result, error } = JSON.parse(data);
    waiting.get(id)?.(error ?? result);
  };
  const send = (method, params = {}) =>
    new Promise((done) => {
      waiting.set(++last, done);
      socket.send(JSON.stringify({ id: last, method, params }));
    });
  const run = async (expression) => {
    const answer = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    assert(!answer.exceptionDetails, JSON.stringify(answer.exceptionDetails ?? answer));
    return answer.result.value;
  };
  return {
    run,
    app: (command, args = {}) =>
      run(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`),
    shows: (text) => until(`"${text}"`, () => run(`document.body.innerText.includes(${JSON.stringify(text)})`)),
    async photograph(name) {
      const { data } = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(pictures, name), data, "base64");
    },
  };
}

/** A made-up editor window. It talks through the extension's own code. */
function openEditor(folder) {
  const address = findApp("win32", folder);
  const messages = [];
  const connection = connect(address.path, "made-up-token", (m) => messages.push(m), () => {});
  const next = (type) => until(type, () => messages.splice(0).find((m) => m.type === type));
  return { ...connection, next };
}

async function checkApp() {
  const dir = realpathSync.native(mkdtempSync(join(tmpdir(), "env-manager-")));
  const data = join(dir, "data");
  const port = 9333;
  const env = 'API_KEY="made-up"\nPORT=4000\n';
  const clone = (name) => {
    const folder = join(dir, name, "shop");
    mkdirSync(join(folder, ".git"), { recursive: true });
    writeFileSync(join(folder, ".git/config"), '[remote "origin"]\n\turl = https://github.com/acme/shop.git\n');
    // Git writes this last, so the app knows that a clone is complete.
    writeFileSync(join(folder, ".git/index"), "");
    return folder;
  };
  const first = clone("first");
  writeFileSync(join(first, ".env"), env);

  const app = spawn(join(root, "src-tauri/target/debug/env-manager.exe"), {
    stdio: "inherit",
    env: {
      ...process.env,
      ENV_MANAGER_TEST: "1",
      ENV_MANAGER_DATA_DIR: data,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
    },
  });
  const seen = new Set();
  try {
    const page = await openPage(port);
    await page.shows("Your env files, in one place");
    await page.shows("Everything stays on this PC.");
    await page.photograph("first-run.png");
    photographScreen("screen.png");

    await until("the pipe", () => findApp("win32", data));
    const editor = openEditor(data);
    assert.equal((await editor.next("access")).access, "waiting");
    await page.app("connect_editors", { apps: [process.execPath] });
    assert.equal((await editor.next("access")).access, "allowed");

    editor.send({ type: "folders", folders: [first] });
    const project = await until("the project", async () => (await page.app("overview")).projects[0]);
    assert.equal(project.name, "shop");
    assert.equal(await page.app("reveal_value", { id: project.id, file: ".env", key: "API_KEY" }), "made-up");
    await page.shows("API_KEY");
    await page.photograph("project.png");

    const second = clone("second");
    editor.send({ type: "folders", folders: [first, second] });
    const offer = await editor.next("offer");
    assert.equal(offer.folder, second);
    assert.match(offer.changed, /^today at \d\d:\d\d$/);
    editor.send({ type: "restore", folder: second });
    assert.deepEqual((await editor.next("restored")).files, [".env"]);
    assert.equal(readFileSync(join(second, ".env"), "utf8"), env);
    const rules = execFileSync("icacls", [join(second, ".env")], { encoding: "utf8" });
    assert.equal(rules.match(/:\(F\)/g)?.length, 2, rules);

    await page.app("lock");
    await page.shows("Use Windows Hello or your Windows password");
    await page.photograph("locked.png");
    await page.app("unlock");
    await page.shows("API_KEY");

    for (const end = Date.now() + 20_000; Date.now() < end; await wait(500)) {
      for (const address of connections(app.pid)) seen.add(address);
    }
    assert.equal(app.exitCode, null);
  } catch (e) {
    photographScreen("failure.png");
    throw e;
  } finally {
    app.kill();
  }
  assert.deepEqual([...seen], [], "the app talked to other computers");
  console.log("The app works: window, editor, restore, lock. It talked to no other computer.");
}

async function checkInstaller() {
  const name = "Environment Manager";
  const data = dataFolder("win32", "", process.env.LOCALAPPDATA);
  assert(!existsSync(data), `${data} is already there. This check is only for a computer without the app.`);
  const bundles = join(root, "src-tauri/target/release/bundle/nsis");
  const installer = readdirSync(bundles).find((file) => file.endsWith("-setup.exe"));
  execFileSync(join(bundles, installer), ["/S"]);
  const folder = join(process.env.LOCALAPPDATA, name);
  const program = join(folder, "env-manager.exe");
  const shortcut = join(process.env.APPDATA, "Microsoft/Windows/Start Menu/Programs", `${name}.lnk`);
  await until("the installed app", () => existsSync(program) && existsSync(shortcut));
  // Notifications only arrive when Windows knows the shortcut by the app's ID.
  const id = powershell(`(Get-StartApps | Where-Object Name -eq '${name}').AppID`);
  assert.equal(id, "com.bhagaskuro.envmanager");

  const text = readFileSync(program, "latin1");
  assert(!text.includes("ENV_MANAGER_TEST"), "this build has test switches");

  const running = () => powershell("(Get-Process env-manager -ErrorAction SilentlyContinue).Count");
  const app = spawn(program, ["--at-login"], { stdio: "ignore" });
  const address = await until("the pipe", () => findApp("win32", data));
  assert.equal(address.program.toLowerCase(), program.toLowerCase());
  assert.match(execFileSync("cmdkey", ["/list"], { encoding: "utf8" }), /com\.bhagaskuro\.envmanager/);
  const title = () => powershell(`(Get-Process -Id ${app.pid}).MainWindowTitle`);
  assert.equal(title(), "", "it opened a window at login");
  // Opening it again brings up the window of the one that runs.
  execFileSync(program);
  await until("the window", () => title() === name);
  assert.equal(running(), "1");
  await wait(3000);
  photographScreen("installed.png");

  app.kill();
  await until("the app to stop", () => running() === "0");
  execFileSync(join(folder, "uninstall.exe"), ["/S"]);
  await until("the app to be removed", () => !existsSync(program) && !existsSync(shortcut));
  assert(existsSync(data), "removing the app also removed the saved env files");
  rmSync(data, { recursive: true, force: true });
  execFileSync("cmdkey", ["/delete:com.bhagaskuro.envmanager"]);
  console.log("The installer works: installs, opens, opens once, and leaves saved env files alone.");
}

const checks = { app: checkApp, installer: checkInstaller };
await checks[process.argv[2]]();
process.exit(0);
