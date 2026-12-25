import { useEffect, useRef } from "react";
import { X } from "lucide-react";

export interface Message {
  id: number;
  text: string;
  kind: "error" | "done";
}

interface Props {
  message: Message;
  onDismiss: () => void;
}

const TIME = 5000;

export default function Toast({ message, onDismiss }: Props) {
  const element = useRef<HTMLDivElement>(null);

  // As a popover it stays above an open sheet.
  useEffect(() => {
    element.current!.showPopover();
    if (message.kind === "error") return;
    const timer = setTimeout(onDismiss, TIME);
    return () => clearTimeout(timer);
  }, []);

  return (
    <div
      ref={element}
      popover="manual"
      className="toast"
      role={message.kind === "error" ? "alert" : "status"}
    >
      <span>{message.text}</span>
      <button className="icon-button" aria-label="Dismiss" onClick={onDismiss}>
        <X />
      </button>
    </div>
  );
}
