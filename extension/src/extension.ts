import { execFile } from "node:child_process";
import { randomBytes } from "node:crypto";
import { homedir } from "node:os";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import * as vscode from "vscode";
import { connect, question, type Access, type Connection, type Message, type Offer } from "./connection";

const APP = "com.bhagaskuro.envmanager";
const DOWNLOAD = "https://github.com/bhagaskuro/environment-manager/releases";
const RETRY = 10_000;
const TOKEN = "token";
const DECLINED = "declined";

export async function activate(context: vscode.ExtensionContext) {
  context.subscriptions.push(vscode.commands.registerCommand("envManager.open", openApp));
  if (process.platform !== "darwin") return;
  const token = await loadToken(context.secrets);
  const path = socketPath(context);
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

  // Folders on another machine or inside a virtual file system aren't on this Mac.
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
    if (connection || stopped) return;
    connection = connect(path, token, onMessage, () => {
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

function openApp() {
  if (process.platform !== "darwin") {
    return void vscode.window.showInformationMessage("Environment Manager is only available for Mac.");
  }
  execFile("/usr/bin/open", ["-b", APP], async (error) => {
    if (!error) return;
    const answer = await vscode.window.showErrorMessage("Environment Manager isn’t installed on this Mac.", "Get the App");
    if (answer) await vscode.env.openExternal(vscode.Uri.parse(DOWNLOAD));
  });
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

function socketPath(context: vscode.ExtensionContext) {
  const test = process.env.ENV_MANAGER_SOCKET;
  if (test && context.extensionMode !== vscode.ExtensionMode.Production) return test;
  return join(homedir(), "Library/Application Support", APP, "editor.sock");
}
