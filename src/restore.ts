// Puts the settings back to how they were when Tephra was first opened. The chats stay, and so do their order and the scheduled tasks.
import { invoke, WEB } from "./bridge";
import { again } from "./remote";
import { change, DEFAULTS, OWN } from "./settings";
import { choose, currentModel, idle, useAddress } from "./store";

const copy = <T>(x: T): T => JSON.parse(JSON.stringify(x));

export async function restore() {
  // Another device has only its own look to put back.
  if (WEB) return void change(Object.fromEntries(OWN.map((k) => [k, DEFAULTS[k]])) as any);
  if (!idle()) throw "Wait until the current work is finished, or stop it.";
  const { pinned, archived, order, folders, moved, ids, tasks, ...first } = copy(DEFAULTS);
  change(first);
  choose("mode", "auto");
  choose("effort", currentModel()?.reasoning?.default_effort ?? "");
  await again();
  await useAddress("");
  // This comes last, as Tephra starts again for it.
  if (await invoke<boolean>("admin")) await invoke("set_admin", { on: false });
}
