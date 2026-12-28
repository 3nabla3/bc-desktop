import { invoke } from "@tauri-apps/api/core";
import { check } from "@tauri-apps/plugin-updater";
import { ask } from "@tauri-apps/plugin-dialog";
import { relaunch } from "@tauri-apps/plugin-process";

export async function checkForUpdate() {
  try {
    const update = await check();
    if (!update) return;
    const available = `Beanbook ${update.version} is available (you have ${update.currentVersion}).`;
    // The dialog shows plain text, not Markdown
    const notes = update.body?.trim().replace(/^- /gm, "• ");
    const yes = await ask(
      notes
        ? `${available}\n\nWhat's new:\n${notes}\n\nInstall and restart now?`
        : `${available} Install and restart now?`,
      {
        title: "Update available",
        kind: "info",
        okLabel: "Install",
        cancelLabel: "Later",
      },
    );
    if (!yes) return;
    // A running Fava would keep its files, and the app, in use.
    await invoke("close_fava");
    await update.downloadAndInstall();
    await relaunch();
  } catch (e) {
    // Offline or no published release yet: the app must still start normally
    console.warn("Update check failed:", e);
  }
}
