/** Account root type, picked before the rest of the name: beancount allows only these 5 roots. */
export default function RootSelect(props: {
  roots: string[];
  value: string;
  onChange: (v: string) => void;
}) {
  return (
    <select
      aria-label="Account type"
      value={props.value}
      onChange={(e) => props.onChange(e.target.value)}
    >
      {props.roots.map((r) => (
        <option key={r}>{r}</option>
      ))}
    </select>
  );
}
