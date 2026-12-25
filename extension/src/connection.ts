import { createConnection } from "node:net";

export type Access = "waiting" | "allowed" | "refused";

/** Env files saved in the app that an open folder doesn't have. */
export interface Offer {
  folder: string;
  name: string;
  files: string[];
  /** How many keys have a value. */
  values: number;
  updatedAt: number;
  /** The same moment as text: `today at 14:32`. */
  changed: string;
}

export type Message =
  | { type: "access"; access: Access }
  | ({ type: "offer" } & Offer)
  | { type: "restored"; folder: string; files: string[] }
  | { type: "failed"; folder: string; message: string };

export type Request =
  | { type: "hello"; token: string }
  | { type: "folders"; folders: string[] }
  | { type: "restore"; folder: string };

export interface Connection {
  send(request: Request): void;
  close(): void;
}

/** Connects to the app. `onClose` is called once, also when the app isn't running. */
export function connect(
  path: string,
  token: string,
  onMessage: (message: Message) => void,
  onClose: () => void,
): Connection {
  const socket = createConnection(path);
  const send = (request: Request) => socket.write(`${JSON.stringify(request)}\n`);
  let received = "";
  socket.setEncoding("utf8");
  socket.on("connect", () => send({ type: "hello", token }));
  socket.on("data", (text: string) => {
    const lines = (received + text).split("\n");
    received = lines.pop()!;
    for (const line of lines) onMessage(JSON.parse(line));
  });
  // Always followed by `close`.
  socket.on("error", () => {});
  socket.on("close", onClose);
  return { send, close: () => socket.destroy() };
}

/** What to ask, and the button that says yes. */
export function question(offer: Offer) {
  const one = offer.files.length === 1;
  const saved = one ? `a saved ${offer.files[0]}` : `${offer.files.length} saved env files`;
  const values = `${offer.values} ${offer.values === 1 ? "value" : "values"}`;
  return {
    text: `${offer.name} has ${saved} with ${values}, last changed ${offer.changed}. Restore ${one ? "it" : "them"} to this folder?`,
    yes: one ? `Restore ${offer.files[0]}` : "Restore Files",
  };
}
