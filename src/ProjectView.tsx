import ImportView from "./ImportView";

export default function ProjectView(props: { project: string; onClose: () => void }) {
  return (
    <div>
      <button onClick={props.onClose}>Close project</button>
      <ImportView project={props.project} />
    </div>
  );
}
