import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";

/** Listens for files dropped on the window. True while some are dragged over it. */
export function useFileDrop(onDrop: (paths: string[]) => void) {
  const [isOver, setIsOver] = useState(false);

  const latest = useRef(onDrop);
  latest.current = onDrop;
  useEffect(() => {
    const unlisten = getCurrentWebview().onDragDropEvent(({ payload }) => {
      setIsOver(payload.type === "enter" || payload.type === "over");
      // Windows can report a drop without files, such as dragged text.
      if (payload.type === "drop" && payload.paths.length)
        latest.current(payload.paths);
    });
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  return isOver;
}
