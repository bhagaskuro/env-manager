import { randomUUID } from "node:crypto";
import { mkdtempSync } from "node:fs";
import { createServer, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test, vi } from "vitest";
import { connect, question, type Message, type Offer } from "./connection";

const path = () =>
  process.platform === "win32"
    ? `\\\\.\\pipe\\env-manager-test-${randomUUID()}`
    : join(mkdtempSync(join(tmpdir(), "env-")), "s");
const offer: Offer = {
  folder: "/code/shop",
  name: "shop",
  files: [".env"],
  values: 9,
  updatedAt: 1,
  changed: "today at 14:32",
};

test("introduces itself and puts split messages back together", async () => {
  const at = path();
  const received: string[] = [];
  const server = createServer((socket: Socket) => {
    socket.on("data", (data) => received.push(String(data)));
    const text = `{"type":"access","access":"allowed"}\n${JSON.stringify({ type: "offer", ...offer, name: "kafé" })}\n`;
    const bytes = Buffer.from(text);
    // Cuts right through the two bytes of é.
    const cut = bytes.indexOf(0xc3) + 1;
    socket.write(bytes.subarray(0, cut));
    setTimeout(() => socket.end(bytes.subarray(cut)), 20);
  });
  await new Promise<void>((done) => server.listen(at, done));

  const messages: Message[] = [];
  await new Promise<void>((done) => connect(at, "secret", (m) => messages.push(m), done));
  server.close();
  expect(received.join("")).toBe('{"type":"hello","token":"secret"}\n');
  expect(messages).toEqual([
    { type: "access", access: "allowed" },
    { type: "offer", ...offer, name: "kafé" },
  ]);
});

test("reports once when the app isn't running", async () => {
  const onClose = vi.fn();
  connect(path(), "secret", () => {}, onClose);
  await vi.waitFor(() => expect(onClose).toHaveBeenCalled());
  await new Promise((done) => setTimeout(done, 20));
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("asks about one file or several", () => {
  expect(question(offer)).toEqual({
    text: "shop has a saved .env with 9 values, last changed today at 14:32. Restore it to this folder?",
    yes: "Restore .env",
  });
  const several = question({ ...offer, files: [".env", "api/.env"], values: 1 });
  expect(several.text).toContain("2 saved env files with 1 value,");
  expect(several.yes).toBe("Restore Files");
});
