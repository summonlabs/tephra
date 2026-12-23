// Windows notifications, only while Tephra is not the window in front.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

const plain = (s: string) => s.replace(/```[\s\S]*?(```|$)/g, " ").replace(/[*_`#>]+/g, "").replace(/\s+/g, " ").trim().slice(0, 180);

export async function notify(session: string, title: string, body: string) {
  if (await getCurrentWindow().isFocused()) return;
  await invoke("notify", { session, title: plain(title), body: plain(body) }).catch((e) => console.error("notification failed", e));
}

/** Clicking a notification brings Tephra forward; this says which session it was about. */
export const onNotificationClick = (show: (session: string) => void) => listen<string>("notification-clicked", (e) => show(e.payload));
