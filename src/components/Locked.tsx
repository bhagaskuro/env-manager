import { Fingerprint } from "lucide-react";
import { system } from "../platform";
import AppMark from "./AppMark";

interface Props {
  failure: string | null;
  onUnlock: () => void;
}

export default function Locked({ failure, onUnlock }: Props) {
  return (
    <main className="centered">
      <div className="drag-strip" data-tauri-drag-region />
      <AppMark />
      <h1>Environment Manager is locked</h1>
      <p>
        Use {system.unlock} or your {system.password} to see your saved env files.
      </p>
      <button className="unlock" onClick={onUnlock}>
        <Fingerprint />
        Unlock
      </button>
      {failure && (
        <p className="failure" role="alert">
          {failure}
        </p>
      )}
    </main>
  );
}
