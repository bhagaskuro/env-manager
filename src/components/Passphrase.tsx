import { useId, useState } from "react";
import { Eye, EyeOff } from "lucide-react";

export const MIN_PASSPHRASE = 8;

interface Props {
  value: string;
  hint: string;
  isNew?: boolean;
  onChange: (value: string) => void;
}

export default function Passphrase({ value, hint, isNew, onChange }: Props) {
  const [shown, setShown] = useState(false);
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>Passphrase</label>
      <div className="input">
        <input
          id={id}
          type={shown ? "text" : "password"}
          data-autofocus
          autoComplete={isNew ? "new-password" : "off"}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          aria-describedby={`${id}-hint`}
          value={value}
          onChange={(event) => onChange(event.target.value)}
        />
        <button
          type="button"
          className="icon-button"
          aria-label={shown ? "Hide passphrase" : "Show passphrase"}
          title={shown ? "Hide" : "Show"}
          onClick={() => setShown(!shown)}
        >
          {shown ? <EyeOff /> : <Eye />}
        </button>
      </div>
      <p id={`${id}-hint`}>{hint}</p>
    </div>
  );
}
