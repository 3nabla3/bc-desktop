import React from "react";
import ReactDOM from "react-dom/client";
import "./theme.scss";
import App from "./App";
import { checkForUpdate } from "./updater";

if (!import.meta.env.DEV) checkForUpdate();

// Dark mode follows the OS.
const dark = matchMedia("(prefers-color-scheme: dark)");
const setTheme = () =>
  document.documentElement.setAttribute(
    "data-bs-theme",
    dark.matches ? "dark" : "light",
  );
setTheme();
dark.addEventListener("change", setTheme);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
