/** Account root type, picked before the rest of the name: beancount allows only these 5 roots. */
export default function RootSelect(props: {
  roots: string[];
  value: string;
  onChange: (v: string) => void;
  disabled?: boolean;
}) {
  return (
    <select
      aria-label="Account type"
      value={props.value}
      disabled={props.disabled}
      onChange={(e) => props.onChange(e.target.value)}
    >
      {props.roots.map((r) => (
        <option key={r}>{r}</option>
      ))}
    </select>
  );
}
