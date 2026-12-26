import { FileInput, Fingerprint, Folder, Plug } from "lucide-react";
import { system } from "../platform";
import AppMark from "./AppMark";

interface Props {
  scanning: boolean;
  onChoose: () => void;
  onEditors: () => void;
  onImport: () => void;
}

export default function FirstRun({ scanning, onChoose, onEditors, onImport }: Props) {
  return (
    <main className="centered">
      <div className="drag-strip" data-tauri-drag-region />
      <AppMark />
      <h1>Your env files, in one place</h1>
      <p>
        Open or clone a project in any editor and its .env shows up here. Everything stays on this{" "}
        {system.computer}.
      </p>
      <section className="step">
        <span className="step-icon">
          <Folder />
        </span>
        <div>
          <h2>Choose your code folder</h2>
          <p aria-live="polite">
            {scanning ? "Looking for env files…" : "Any project in it is added automatically."}
          </p>
        </div>
        <button className="button primary" disabled={scanning} onClick={onChoose}>
          Choose Folder
        </button>
      </section>
      <section className="step">
        <span className="step-icon">
          <Plug />
        </span>
        <div>
          <h2>Connect your editors</h2>
          <p>Optional. Adds projects outside that folder, and offers to restore env files right there.</p>
        </div>
        <button className="button" onClick={onEditors}>
          Connect
        </button>
      </section>
      <section className="step">
        <span className="step-icon">
          <FileInput />
        </span>
        <div>
          <h2>Import an export</h2>
          <p>Optional. For env files that you exported on another computer.</p>
        </div>
        <button className="button" onClick={onImport}>
          Import
        </button>
      </section>
      <section className="step">
        <span className="step-icon">
          <Fingerprint />
        </span>
        <div>
          <h2>Opens with {system.unlock}</h2>
          <p>Or your {system.password}. It locks again when you close it or step away.</p>
        </div>
      </section>
    </main>
  );
}
