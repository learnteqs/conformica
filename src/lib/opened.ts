import { listen } from "@tauri-apps/api/event";
import { invoke } from "./ipc";

/**
 * Pass on every package the system opens Conformica with ("Open With" or a
 * command-line path, FR-APP-01; see src-tauri/src/opened.rs): the one the app was
 * started with, and on macOS any that arrives later. Rust keeps the path until it is
 * asked for, and the event only says that there is one. Asking comes after listening,
 * so none is missed in between. Returns a function that stops.
 */
export function onOpenedFile(load: (path: string) => void): () => void {
  const take = () =>
    invoke<string | null>("take_opened_file")
      .then((path) => {
        if (path) load(path);
      })
      .catch(() => {});
  const unlisten = listen("opened-file", take);
  void unlisten.then(take);
  return () => void unlisten.then((stop) => stop());
}
