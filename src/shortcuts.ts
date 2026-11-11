// Keyboard shortcuts: one table of every key the user can change (id, scope, default keys), their
// changes in settings.shortcuts, and the matcher the key handlers ask. A combo is text in a fixed
// order, "Ctrl+Alt+Shift+Key": the key as KeyboardEvent.key names it ("F2", "Enter", "ArrowUp"),
// letters and digits upper-case, " " as "Space". Keys that are not shortcuts stay fixed: Enter / Esc
// in a rename box, Esc and Tab in dialogs, Esc and Shift / Ctrl while dragging.

import { t } from "./i18n";
import type { Settings } from "./types";

/** desktop: the desktop and the open group (one window, one key handler). */
export type ShortcutScope = "desktop" | "quickLook" | "search";

type Def<I extends string = string> = {
  id: I;
  scope: ShortcutScope;
  keys: readonly string[];
  /** acts only with icons selected / with none, so the two kinds may share a key */
  when?: "selection" | "noSelection";
  /** also matches with Shift added, which extends the selection */
  shift?: boolean;
};

const def = <I extends string>(scope: ShortcutScope, id: I, keys: string[], more?: Pick<Def, "when" | "shift">): Def<I> => ({ id, scope, keys, ...more });

/** In the order the Settings window lists them; the defaults are the keys of 0.3.7. */
export const SHORTCUTS = [
  def("desktop", "open", ["Enter"]),
  def("desktop", "quickLook", ["Space"]),
  def("desktop", "rename", ["F2"]),
  def("desktop", "customize", ["Ctrl+E"]),
  def("desktop", "properties", ["Alt+Enter"]),
  def("desktop", "menu", ["Shift+F10", "ContextMenu"]),
  def("desktop", "copy", ["Ctrl+C"]),
  def("desktop", "cut", ["Ctrl+X"]),
  def("desktop", "paste", ["Ctrl+V"]),
  def("desktop", "copyPath", ["Ctrl+Shift+C", "Ctrl+Shift+P"], { when: "selection" }),
  def("desktop", "delete", ["Delete"]),
  def("desktop", "deleteForGood", ["Shift+Delete"]),
  def("desktop", "undo", ["Ctrl+Z"]),
  def("desktop", "redo", ["Ctrl+Y", "Ctrl+Shift+Z"]),
  def("desktop", "selectAll", ["Ctrl+A"]),
  def("desktop", "back", ["Escape"]),
  def("desktop", "newGroup", ["Ctrl+Shift+N"]),
  def("desktop", "refresh", ["F5"]),
  def("desktop", "palette", ["Ctrl+Shift+P"], { when: "noSelection" }),
  def("desktop", "navUp", ["ArrowUp"], { shift: true }),
  def("desktop", "navDown", ["ArrowDown"], { shift: true }),
  def("desktop", "navLeft", ["ArrowLeft"], { shift: true }),
  def("desktop", "navRight", ["ArrowRight"], { shift: true }),
  def("desktop", "navFirst", ["Home"], { shift: true }),
  def("desktop", "navLast", ["End"], { shift: true }),
  def("desktop", "pagePrev", ["PageUp"], { shift: true }),
  def("desktop", "pageNext", ["PageDown"], { shift: true }),
  def("quickLook", "qlClose", ["Space", "Escape"]),
  def("quickLook", "qlPrev", ["ArrowLeft"]),
  def("quickLook", "qlNext", ["ArrowRight"]),
  def("quickLook", "qlOpen", ["Enter"]),
  def("search", "searchClose", ["Escape"]),
  def("search", "searchUp", ["ArrowUp"]),
  def("search", "searchDown", ["ArrowDown"]),
  def("search", "searchRun", ["Enter"]),
];

export type ShortcutId = (typeof SHORTCUTS)[number]["id"];
/** id → its keys, only for the changed ones; [] = turned off. */
export type ShortcutMap = Settings["shortcuts"];

const byId = new Map<string, Def>(SHORTCUTS.map((d) => [d.id, d]));

/** The keys a shortcut answers to now. */
export const keysOf = (id: ShortcutId, user: ShortcutMap): readonly string[] => user[id] ?? byId.get(id)!.keys;

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "AltGraph", "CapsLock", "NumLock", "ScrollLock", "Fn", "OS", "Dead", "Unidentified", "Process"]);
const join = (ctrl: boolean, alt: boolean, shift: boolean, key: string) =>
  `${ctrl ? "Ctrl+" : ""}${alt ? "Alt+" : ""}${shift ? "Shift+" : ""}${key}`;

type KeyLike = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">;

/** The combo a key press makes; null for a modifier on its own. */
export function comboOf(e: KeyLike): string | null {
  if (!e.key || MODIFIER_KEYS.has(e.key)) return null;
  let key = e.key === " " ? "Space" : e.key;
  if (key.length === 1) {
    // a letter by what the key prints (Ctrl+C like Explorer; "ı" is I); Shift+1 stays "1", not "!"
    const up = key.toUpperCase();
    const phys = /^(?:Key([A-Z])|Digit(\d))$/.exec(e.code);
    key = /^[A-Z0-9]$/.test(up) || !phys ? up : (phys[1] ?? phys[2]);
  }
  // the Windows key counts as Ctrl, as it always did here
  return join(e.ctrlKey || e.metaKey, e.altKey, e.shiftKey, key);
}

const MODS = ["Ctrl", "Alt", "Shift"] as const;
const MOD_PREFIX = /^(Ctrl|Alt|Shift)\+(?=.)/;

/** "Shift+Ctrl+P" → Ctrl and Shift, "P" ("Ctrl++" is Ctrl and "+"). */
function split(s: string): { mods: Set<string>; key: string } {
  const mods = new Set<string>();
  let key = s;
  for (let m = MOD_PREFIX.exec(key); m; m = MOD_PREFIX.exec(key)) {
    mods.add(m[1]);
    key = key.slice(m[0].length);
  }
  return { mods, key };
}

/** A combo written in any modifier order, in the fixed one; null when it is not a combo. */
export function parseCombo(s: unknown): string | null {
  if (typeof s !== "string" || s.length > 40) return null;
  const { mods, key } = split(s);
  if (!key || MODIFIER_KEYS.has(key) || (MODS as readonly string[]).includes(key) || (key.length > 1 && key.includes("+"))) return null;
  return join(mods.has("Ctrl"), mods.has("Alt"), mods.has("Shift"), key.length === 1 ? key.toUpperCase() : key);
}

/** The persisted changes: known ids only, valid combos in the fixed order, at most 4 each. */
export function normalizeShortcuts(raw: unknown): ShortcutMap {
  const out: ShortcutMap = {};
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return out;
  for (const d of SHORTCUTS) {
    const v = (raw as Record<string, unknown>)[d.id];
    if (!Array.isArray(v)) continue;
    out[d.id] = [...new Set(v.map(parseCombo).filter((c): c is string => !!c))].slice(0, 4);
  }
  return out;
}

/**
 * The shortcut a key press triggers in `scope`, or null. `selected`: icons are selected (decides
 * between shortcuts that share a key, like Ctrl+Shift+P). `shift`: it came with Shift added.
 */
export function matchShortcut(e: KeyLike, scope: ShortcutScope, user: ShortcutMap, selected = false): { id: ShortcutId; shift: boolean } | null {
  const c = comboOf(e);
  if (!c) return null;
  const fits = SHORTCUTS.filter((d) => d.scope === scope && (!d.when || (d.when === "selection") === selected));
  const exact = fits.find((d) => keysOf(d.id, user).includes(c));
  if (exact) return { id: exact.id, shift: false };
  if (!e.shiftKey) return null;
  const plain = c.replace("Shift+", "");
  const extended = fits.find((d) => d.shift && keysOf(d.id, user).includes(plain));
  return extended ? { id: extended.id, shift: true } : null;
}

/** Every combo a shortcut takes, its Shift variants too. */
function reach(d: Def, user: ShortcutMap): string[] {
  const keys = keysOf(d.id as ShortcutId, user);
  return d.shift ? [...keys, ...keys.filter((k) => !k.includes("Shift+")).map((k) => parseCombo(`Shift+${k}`)!)] : [...keys];
}

/** For each shortcut that shares a key with another one of its scope: the other ones. */
export function shortcutConflicts(user: ShortcutMap): Map<ShortcutId, ShortcutId[]> {
  const out = new Map<ShortcutId, ShortcutId[]>();
  for (const a of SHORTCUTS) {
    const mine = reach(a, user);
    for (const b of SHORTCUTS) {
      if (a === b || a.scope !== b.scope || (a.when && b.when && a.when !== b.when)) continue;
      if (reach(b, user).some((k) => mine.includes(k))) out.set(a.id, [...(out.get(a.id) ?? []), b.id]);
    }
  }
  return out;
}

const SYMBOLS: Record<string, string> = { ArrowUp: "↑", ArrowDown: "↓", ArrowLeft: "←", ArrowRight: "→", Escape: "Esc" };

/** A combo as people read it; `menu`: with Windows' own modifier names, for a native menu. */
export function formatCombo(c: string, menu = false): string {
  const names = menu ? { Ctrl: t.cm.keyCtrl, Alt: t.cm.keyAlt, Shift: t.cm.keyShift } : { Ctrl: "Ctrl", Alt: "Alt", Shift: "Shift" };
  const { mods, key } = split(c);
  const shown = key === "Space" ? t.kbSpace : key === "ContextMenu" ? t.kbMenuKey : (SYMBOLS[key] ?? key);
  return [...MODS.filter((m) => mods.has(m)).map((m) => names[m]), shown].join("+");
}

/** "\tF2" after a native menu entry's text: the shortcut's first key, nothing when it is off. */
export function menuHint(id: ShortcutId, user: ShortcutMap): string {
  const k = keysOf(id, user)[0];
  return k ? `\t${formatCombo(k, true)}` : "";
}
