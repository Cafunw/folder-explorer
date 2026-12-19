// The dialogs of the native desktop (customize, add app, PIN, Quick Look). That desktop is painted
// without a browser engine (src-tauri/src/native), so this page exists only while one of them is open:
// it loads the state from the disk, shows the dialog, hands the changed layout back (`save_layout` from
// this window reaches the desktop as "layout-edited") and closes its window.

import { emit } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { MotionConfig } from "motion/react";
import { useEffect, useRef } from "react";
import { api, on } from "../api";
import { normalizeSettings } from "../settings";
import { Dialogs } from "./Dialogs";
import { dirKey, liveItem, useLive } from "./live";
import { requestUnlock } from "./locks";
import { QuickLook } from "./QuickLook";
import { applySettings, flushSave, initDesktop, refreshItems, useDesk, useReducedMotion, type DialogState } from "./store";
import { Toasts } from "./Toasts";

/** How long a closing dialog is still seen. */
const EXIT_MS = 220;

/** `dir`: what it is about is a file of a live group, in this folder. */
type Wanted = NonNullable<DialogState> & { dir?: string | null };

const wanted = (window as unknown as { __FE_DIALOG__?: Wanted }).__FE_DIALOG__ ?? null;

/** The files next to it, like a live group's panel has them (the desktop keeps watching the folder). */
async function loadDir(dir: string) {
  const items = await api.listFolder(dir);
  useLive.setState({ dirs: { [dirKey(dir)]: { items, failed: false } } });
}

async function leave() {
  await flushSave().catch(() => {});
  await getCurrentWindow().close();
}

/** What the dialog is about is still there (a page without a dialog would only be in the way). */
function exists(d: NonNullable<DialogState>): boolean {
  const { layout, itemMap } = useDesk.getState();
  return !("id" in d) || !!layout.folders[d.id] || itemMap.has(d.id) || !!liveItem(d.id);
}

export function DialogHost() {
  const dialog = useDesk((s) => s.dialog);
  const reduce = useReducedMotion();
  const shown = useRef(false);

  useEffect(() => {
    const unsubs = [
      on<{ renames: { from: string; to: string }[] }>("desktop-changed", (p) => refreshItems(p?.renames ?? []).catch(console.error)),
      on<{ settings: unknown }>("settings-changed", (p) => applySettings(normalizeSettings(p.settings))),
    ];
    initDesktop(false)
      .then(() => (wanted?.dir ? loadDir(wanted.dir) : undefined))
      .then(() => {
        if (!wanted || !exists(wanted)) return leave();
        if (wanted.kind === "unlock") requestUnlock(wanted.id, () => void emit("group-unlocked", { id: wanted.id }));
        else useDesk.setState({ dialog: wanted });
      })
      .catch((e) => {
        console.error("dialog", e);
        return leave();
      });
    return () => unsubs.forEach((u) => void u.then((f) => f()));
  }, []);

  useEffect(() => {
    if (dialog) {
      shown.current = true;
      return;
    }
    if (!shown.current) return;
    const timer = window.setTimeout(() => void leave(), EXIT_MS);
    return () => window.clearTimeout(timer);
  }, [dialog]);

  return (
    <MotionConfig reducedMotion={reduce ? "always" : "user"}>
      <div className="desktop-root">
        <Dialogs />
        <QuickLook />
        <Toasts />
      </div>
    </MotionConfig>
  );
}
