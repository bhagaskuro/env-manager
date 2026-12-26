interface Props {
  onTurnOn: () => void;
  onDismiss: () => void;
}

export default function LoginOffer({ onTurnOn, onDismiss }: Props) {
  return (
    <section className="offer" aria-label="Open at login">
      <strong>Open at login?</strong>
      <p>Env files are only collected while Environment Manager runs. It starts without its window.</p>
      <div>
        <button className="button" onClick={onDismiss}>
          Not Now
        </button>
        <button className="button primary" onClick={onTurnOn}>
          Turn On
        </button>
      </div>
    </section>
  );
}
