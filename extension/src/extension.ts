import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { homedir } from "node:os";
import { setTimeout as wait } from "node:timers/promises";
import * as vscode from "vscode";
import { APP, dataFolder, findApp } from "./app";
import { connect, question, type Access, type Connection, type Message, type Offer } from "./connection";

const DOWNLOAD = "https://github.com/bhagaskuro/environment-manager/releases";
const RETRY = 10_000;
const TOKEN = "token";
const DECLINED = "declined";

export async function activate(context: vscode.ExtensionContext) {
  const folder = appFolder(context);
  context.subscriptions.push(vscode.commands.registerCommand("envManager.open", () => openApp(folder)));
  if (!folder) return;
  const token = await loadToken(context.secrets);
  const status = vscode.window.createStatusBarItem("envManager.status", vscode.StatusBarAlignment.Right);
  status.name = "Environment Manager";
  status.command = "envManager.open";

  let connection: Connection | null = null;
  let stopped = false;
  const asking = new Set<string>();

  const showAccess = (access: Access | null) => {
    if (access === "allowed") {
      status.text = "Environment Manager connected";
      status.tooltip = "Env files of the projects in this window are saved. Click to open the app.";
      status.show();
    } else if (access === "waiting") {
      status.text = "$(warning) Allow in Environment Manager";
      status.tooltip = "Environment Manager doesn’t save from this editor yet. Click to open the app and allow it.";
      status.show();
    } else {
      status.hide();
    }
  };

  // Folders on another machine or inside a virtual file system aren't on this computer.
  const sendFolders = () => {
    const local = (vscode.workspace.workspaceFolders ?? []).filter((f) => f.uri.scheme === "file");
    connection?.send({ type: "folders", folders: local.map((f) => f.uri.fsPath) });
  };

  const ask = async (offer: Offer) => {
    // A newer saved version, or a new clone in the same place, is a new question.
    const id = `${offer.folder}\n${offer.updatedAt}`;
    const declined = context.workspaceState.get<string[]>(DECLINED, []);
    if (asking.has(id) || declined.includes(id)) return;
    asking.add(id);
    const { text, yes } = question(offer);
    const answer = await vscode.window.showInformationMessage(text, yes, "Not Now");
    asking.delete(id);
    if (answer === yes) {
      if (connection) connection.send({ type: "restore", folder: offer.folder });
      else void vscode.window.showErrorMessage("Nothing was restored. Open Environment Manager and try again.");
    } else await context.workspaceState.update(DECLINED, [...declined, id].slice(-20));
  };

  const onMessage = (message: Message) => {
    switch (message.type) {
      case "access":
        showAccess(message.access);
        if (message.access === "allowed") sendFolders();
        return;
      case "offer":
        return void ask(message);
      case "restored":
        return void vscode.window.setStatusBarMessage(`Restored ${message.files.join(", ")}`, 5000);
      case "failed":
        return void vscode.window.showErrorMessage(`Nothing was restored. ${message.message}`);
    }
  };

  // The app may start later than the editor, or restart.
  const keepConnected = () => {
    const address = connection || stopped ? null : findApp(process.platform, folder);
    if (!address) return;
    connection = connect(address.path, token, onMessage, () => {
      connection = null;
      if (!stopped) showAccess(null);
    });
  };
  keepConnected();
  const retry = setInterval(keepConnected, RETRY);

  context.subscriptions.push(
    status,
    vscode.workspace.onDidChangeWorkspaceFolders(sendFolders),
    {
      dispose() {
        stopped = true;
        clearInterval(retry);
        connection?.close();
      },
    },
  );
}

function openApp(folder: string | null) {
  if (!folder) {
    return void vscode.window.showInformationMessage("Environment Manager is only available for Mac and Windows.");
  }
  if (process.platform === "darwin") return start("/usr/bin/open", ["-b", APP]);
  const program = findApp(process.platform, folder)?.program;
  if (program) start(program, []);
  else void offerDownload("Environment Manager hasn’t been opened on this PC yet. Open it once from the Start menu.");
}

/** The app keeps running when the editor closes. */
function start(program: string, args: string[]) {
  const child = spawn(program, args, { detached: true, stdio: "ignore" });
  const failed = () => void offerDownload("Environment Manager isn’t installed on this computer.");
  child.on("error", failed);
  // `open` is done right away, and says so when it can't find the app.
  if (process.platform === "darwin") child.on("exit", (code) => code && failed());
  child.unref();
}

async function offerDownload(problem: string) {
  const answer = await vscode.window.showErrorMessage(problem, "Get the App");
  if (answer) await vscode.env.openExternal(vscode.Uri.parse(DOWNLOAD));
}

/** Tells the app that it's this extension, and not another one in the same editor. */
async function loadToken(secrets: vscode.SecretStorage) {
  const saved = await secrets.get(TOKEN);
  if (saved) return saved;
  const created = randomBytes(32).toString("hex");
  await secrets.store(TOKEN, created);
  // Several windows can do this at once the first time. They all go with the last one stored.
  await wait(500);
  return (await secrets.get(TOKEN)) ?? created;
}

function appFolder(context: vscode.ExtensionContext) {
  const test = process.env.ENV_MANAGER_DATA_DIR;
  if (test && context.extensionMode !== vscode.ExtensionMode.Production) return test;
  return dataFolder(process.platform, homedir(), process.env.LOCALAPPDATA);
}
