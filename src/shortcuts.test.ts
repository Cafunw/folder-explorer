import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS, normalizeSettings } from "./settings";
import { comboOf, formatCombo, matchShortcut, menuHint, normalizeShortcuts, parseCombo, SHORTCUTS, shortcutConflicts } from "./shortcuts";

type Press = { key: string; code?: string; ctrl?: boolean; alt?: boolean; shift?: boolean; meta?: boolean };
const ev = (p: Press) => ({
  key: p.key,
  code: p.code ?? (/^[a-z]$/i.test(p.key) ? `Key${p.key.toUpperCase()}` : ""),
  ctrlKey: !!p.ctrl,
  altKey: !!p.alt,
  shiftKey: !!p.shift,
  metaKey: !!p.meta,
});
const hit = (p: Press, selected = false, user = {}) => matchShortcut(ev(p), "desktop", user, selected);

describe("comboOf", () => {
  it("names a press in the fixed order", () => {
    expect(comboOf(ev({ key: "p", ctrl: true, shift: true }))).toBe("Ctrl+Shift+P");
    expect(comboOf(ev({ key: "Enter", alt: true }))).toBe("Alt+Enter");
    expect(comboOf(ev({ key: " " }))).toBe("Space");
    expect(comboOf(ev({ key: "F2" }))).toBe("F2");
    expect(comboOf(ev({ key: "c", meta: true }))).toBe("Ctrl+C");
  });
  it("waits for the key after a modifier", () => {
    expect(comboOf(ev({ key: "Control", ctrl: true }))).toBeNull();
    expect(comboOf(ev({ key: "Shift", shift: true }))).toBeNull();
  });
  it("reads letters and digits the same on any layout", () => {
    expect(comboOf(ev({ key: "!", code: "Digit1", shift: true }))).toBe("Shift+1");
    expect(comboOf(ev({ key: "ı", code: "KeyI", ctrl: true }))).toBe("Ctrl+I"); // Turkish Q
    expect(comboOf(ev({ key: "с", code: "KeyC", ctrl: true }))).toBe("Ctrl+C"); // Cyrillic
    expect(comboOf(ev({ key: "ş", code: "Semicolon" }))).toBe("Ş");
  });
});

describe("parseCombo", () => {
  it("puts modifiers in order and drops what is not a combo", () => {
    expect(parseCombo("Shift+Ctrl+p")).toBe("Ctrl+Shift+P");
    expect(parseCombo("Ctrl++")).toBe("Ctrl++");
    expect(parseCombo("Ctrl")).toBeNull();
    expect(parseCombo("Ctrl+Shift")).toBeNull();
    expect(parseCombo("ctrl+z")).toBeNull();
    expect(parseCombo("")).toBeNull();
    expect(parseCombo(5)).toBeNull();
  });
  it("finds every default already in its fixed form", () => {
    for (const d of SHORTCUTS) for (const k of d.keys) expect(parseCombo(k), `${d.id} ${k}`).toBe(k);
  });
});

describe("matchShortcut with the defaults", () => {
  it("keeps the keys of 0.3.7", () => {
    expect(hit({ key: "z", ctrl: true })?.id).toBe("undo");
    expect(hit({ key: "y", ctrl: true })?.id).toBe("redo");
    expect(hit({ key: "Z", ctrl: true, shift: true })?.id).toBe("redo");
    expect(hit({ key: "a", ctrl: true })?.id).toBe("selectAll");
    expect(hit({ key: "F10", shift: true })?.id).toBe("menu");
    expect(hit({ key: "ContextMenu" })?.id).toBe("menu");
    expect(hit({ key: "Enter", alt: true })?.id).toBe("properties");
    expect(hit({ key: "Enter" })?.id).toBe("open");
    expect(hit({ key: "c", ctrl: true })?.id).toBe("copy");
    expect(hit({ key: "x", ctrl: true })?.id).toBe("cut");
    expect(hit({ key: "v", ctrl: true })?.id).toBe("paste");
    expect(hit({ key: "C", ctrl: true, shift: true }, true)?.id).toBe("copyPath");
    expect(hit({ key: "Delete" })?.id).toBe("delete");
    expect(hit({ key: "Delete", shift: true })?.id).toBe("deleteForGood");
    expect(hit({ key: "N", ctrl: true, shift: true })?.id).toBe("newGroup");
    expect(hit({ key: "e", ctrl: true })?.id).toBe("customize");
    expect(hit({ key: "F2" })?.id).toBe("rename");
    expect(hit({ key: "F5" })?.id).toBe("refresh");
    expect(hit({ key: " " })?.id).toBe("quickLook");
    expect(hit({ key: "Escape" })?.id).toBe("back");
  });
  it("opens the palette with Ctrl+Shift+P unless icons are selected", () => {
    expect(hit({ key: "P", ctrl: true, shift: true }, false)?.id).toBe("palette");
    expect(hit({ key: "P", ctrl: true, shift: true }, true)?.id).toBe("copyPath");
    expect(hit({ key: "C", ctrl: true, shift: true }, false)).toBeNull();
  });
  it("walks with the arrows, Shift extending the selection", () => {
    expect(hit({ key: "ArrowDown" })).toEqual({ id: "navDown", shift: false });
    expect(hit({ key: "ArrowDown", shift: true })).toEqual({ id: "navDown", shift: true });
    expect(hit({ key: "PageDown" })?.id).toBe("pageNext");
    expect(hit({ key: "Home" })?.id).toBe("navFirst");
    expect(hit({ key: "ArrowDown", ctrl: true })).toBeNull();
  });
  it("leaves plain typing to search", () => {
    expect(hit({ key: "a" })).toBeNull();
    expect(hit({ key: "Shift", shift: true })).toBeNull();
  });
  it("keeps the other scopes apart", () => {
    expect(matchShortcut(ev({ key: "Escape" }), "search", {})?.id).toBe("searchClose");
    expect(matchShortcut(ev({ key: " " }), "quickLook", {})?.id).toBe("qlClose");
    expect(matchShortcut(ev({ key: "ArrowRight" }), "quickLook", {})?.id).toBe("qlNext");
    expect(matchShortcut(ev({ key: "F2" }), "search", {})).toBeNull();
  });
});

describe("matchShortcut with the user's keys", () => {
  it("moves and turns off a shortcut", () => {
    const user = { rename: ["F3"], refresh: [] };
    expect(hit({ key: "F2" }, false, user)).toBeNull();
    expect(hit({ key: "F3" }, false, user)?.id).toBe("rename");
    expect(hit({ key: "F5" }, false, user)).toBeNull();
  });
  it("prefers a key bound with Shift over a Shift-extended walk", () => {
    expect(hit({ key: "ArrowUp", shift: true }, false, { newGroup: ["Shift+ArrowUp"] })?.id).toBe("newGroup");
  });
});

describe("shortcutConflicts", () => {
  it("finds none in the defaults", () => {
    expect([...shortcutConflicts({}).keys()]).toEqual([]);
  });
  it("flags two shortcuts on one key, both ways", () => {
    const c = shortcutConflicts({ copy: ["Ctrl+Z"] });
    expect(c.get("copy")).toEqual(["undo"]);
    expect(c.get("undo")).toEqual(["copy"]);
  });
  it("counts the Shift variant of a walk", () => {
    expect(shortcutConflicts({ newGroup: ["Shift+ArrowUp"] }).get("newGroup")).toEqual(["navUp"]);
  });
  it("lets selection-only and no-selection shortcuts share a key, and other scopes", () => {
    expect(shortcutConflicts({ palette: ["Ctrl+Shift+C"] }).size).toBe(0);
    expect(shortcutConflicts({ palette: ["Ctrl+E"] }).get("palette")).toEqual(["customize"]);
    expect(shortcutConflicts({ searchClose: ["F2"] }).size).toBe(0);
  });
  it("ignores turned-off shortcuts", () => {
    expect(shortcutConflicts({ copy: ["Ctrl+Z"], undo: [] }).size).toBe(0);
  });
});

describe("normalizeShortcuts", () => {
  it("keeps known ids with valid combos only", () => {
    expect(
      normalizeShortcuts({
        rename: ["Shift+Ctrl+r", "Ctrl+Shift+R", "Ctrl+R", "bogus+", 3],
        refresh: [],
        nope: ["F1"],
        undo: "Ctrl+Z",
      }),
    ).toEqual({ rename: ["Ctrl+Shift+R", "Ctrl+R"], refresh: [] });
    expect(normalizeShortcuts({ copy: ["A", "B", "C", "D", "E"] }).copy).toHaveLength(4);
  });
  it("takes anything as input", () => {
    for (const raw of [undefined, null, "x", [], 1]) expect(normalizeShortcuts(raw)).toEqual({});
  });
  it("is part of the settings", () => {
    expect(DEFAULT_SETTINGS.shortcuts).toEqual({});
    expect(normalizeSettings({}).shortcuts).toEqual({});
    expect(normalizeSettings({ shortcuts: { undo: ["Ctrl+U"] } }).shortcuts).toEqual({ undo: ["Ctrl+U"] });
  });
});

describe("formatCombo", () => {
  it("shows arrows, Esc and Space the readable way", () => {
    expect(formatCombo("Shift+ArrowUp")).toBe("Shift+↑");
    expect(formatCombo("Escape")).toBe("Esc");
    expect(formatCombo("Ctrl+Shift+P")).toBe("Ctrl+Shift+P");
  });
  it("puts the shortcut after a native menu entry, nothing when it is off", () => {
    expect(menuHint("rename", {})).toBe("\tF2");
    expect(menuHint("rename", { rename: [] })).toBe("");
    expect(menuHint("customize", {})).toMatch(/^\t.+\+E$/);
  });
});
