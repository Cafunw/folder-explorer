// The dialogs of the native desktop (customize, add app, PIN, Quick Look). That desktop is painted
// without a browser engine (src-tauri/src/native), so this page exists only while one of them is open:
// it loads the state from the disk, shows the dialog, hands the changed layout back (`save_layout` from
// this window reaches the desktop as "layout-edited") and closes its window.

import { emit } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { MotionConfig } from "motion/react";
import { useEffect, useRef } from "react";
import { on } from "../api";
import { normalizeSettings } from "../settings";
import { Dialogs } from "./Dialogs";
import { requestUnlock } from "./locks";
import { QuickLook } from "./QuickLook";
import { applySettings, flushSave, initDesktop, refreshItems, useDesk, useReducedMotion, type DialogState } from "./store";
import { Toasts } from "./Toasts";

/** How long a closing dialog is still seen. */
const EXIT_MS = 220;

const wanted = (window as unknown as { __FE_DIALOG__?: NonNullable<DialogState> }).__FE_DIALOG__ ?? null;

async function leave() {
  await flushSave().catch(() => {});
  await getCurrentWindow().close();
}

/** What the dialog is about is still there (a page without a dialog would only be in the way). */
function exists(d: NonNullable<DialogState>): boolean {
  const { layout, itemMap } = useDesk.getState();
  return !("id" in d) || !!layout.folders[d.id] || itemMap.has(d.id);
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
