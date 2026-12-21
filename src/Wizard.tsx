export default function Wizard(props: { onCreated: (project: string) => void; onCancel: () => void }) {
  return <button onClick={props.onCancel}>Cancel</button>;
}
