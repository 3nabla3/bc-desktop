import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { checkForUpdate } from "./updater";

if (!import.meta.env.DEV) checkForUpdate();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
