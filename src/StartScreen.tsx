export default function StartScreen(props: { message?: string; onOpen: (project: string) => void; onNew: () => void }) {
  return (
    <div>
      {props.message && <p>{props.message}</p>}
      <button onClick={props.onNew}>New project</button>
    </div>
  );
}
