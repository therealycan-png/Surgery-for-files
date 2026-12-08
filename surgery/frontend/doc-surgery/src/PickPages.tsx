// Select pages by typing them ("2-4, 9") or by Odd / Even, instead of
// tapping every circle.
import { useState } from "react";
import { parsePages } from "./Tools";
import { Button } from "./ui";

export function PickPages(props: { count: number; word?: string; onPick: (indexes: number[]) => void }) {
  const word = props.word ?? "pages";
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const pick = () => {
    if (!text.trim()) return setError(`type ${word} like 2-4, 9`);
    const parsed = parsePages(text, props.count);
    if (typeof parsed === "string") return setError(parsed);
    setError(null);
    props.onPick(parsed.sort((a, b) => a - b));
  };
  const every = (odd: boolean) => {
    setError(null);
    props.onPick(Array.from({ length: props.count }, (_, i) => i).filter((i) => (i % 2 === 0) === odd));
  };
  return (
    <form className="ds-pickpages" onSubmit={(e) => { e.preventDefault(); pick(); }}>
      <input inputMode="numeric" enterKeyHint="done" placeholder={`Type ${word}: 2-4, 9`} value={text}
        aria-label={`Type the ${word} to select`} onChange={(e) => { setText(e.target.value); setError(null); }} />
      <Button label="Select" onClick={pick} />
      <Button label="Odd" onClick={() => every(true)} title={`${word} 1, 3, 5…`} />
      <Button label="Even" onClick={() => every(false)} title={`${word} 2, 4, 6…`} />
      {error && <span className="ds-error-text" role="alert">{error}</span>}
    </form>
  );
}
