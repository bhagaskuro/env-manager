/** An equals sign whose value is masked. */
export default function AppMark() {
  return (
    <svg className="app-mark" viewBox="0 0 56 56" aria-hidden="true">
      <rect width="56" height="56" rx="14" fill="#17191c" />
      <rect x="14" y="18" width="28" height="7" rx="3.5" fill="#fff" />
      {[17.5, 28, 38.5].map((x) => (
        <circle key={x} cx={x} cy="34.5" r="3.5" fill="#f4c63d" />
      ))}
    </svg>
  );
}
