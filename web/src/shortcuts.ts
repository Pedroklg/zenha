import { useEffect } from "react";
import type { Session } from "./session.ts";

export type ShortcutAction = "mute" | "deafen" | "talk";
export type Shortcuts = Partial<Record<ShortcutAction, string>>;

type Key = Pick<KeyboardEvent, "code" | "key" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">;

export function chordOf(event: Key): string | undefined {
  if (!event.code || /^(Control|Shift|Alt|Meta)/.test(event.code)) return undefined;
  return [
    event.ctrlKey && "Ctrl",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.metaKey && "Meta",
    event.code,
  ]
    .filter(Boolean)
    .join("+");
}

const KEY_NAMES: Record<string, string> = {
  Space: "Espaço",
  Backquote: "'",
  ArrowUp: "↑",
  ArrowDown: "↓",
  ArrowLeft: "←",
  ArrowRight: "→",
};

export const chordLabel = (chord: string) =>
  chord
    .split("+")
    .map((key) => KEY_NAMES[key] ?? key.replace(/^(Key|Digit)(?=.$)/, ""))
    .join(" + ");

const typesText = ({ target }: Event) =>
  target instanceof HTMLTextAreaElement ||
  (target instanceof HTMLInputElement && !["checkbox", "range", "file"].includes(target.type));

export function useShortcuts(session: Session) {
  useEffect(() => {
    let held: string | undefined;
    const release = () => {
      if (held) session.talk(false);
      held = undefined;
    };
    const press = (event: KeyboardEvent) => {
      const chord = chordOf(event);
      const { mute, deafen, talk } = session.preferences.shortcuts;
      if (!chord || ![mute, deafen, talk].includes(chord)) return;
      const writes = event.key.length === 1 && !event.ctrlKey && !event.altKey && !event.metaKey;
      if (writes && typesText(event)) return;
      event.preventDefault();
      if (event.repeat) return;
      if (chord === mute) void session.toggleMuted();
      if (chord === deafen) session.toggleDeafened();
      if (chord === talk) {
        held = event.code;
        session.talk(true);
      }
    };
    const lift = (event: KeyboardEvent) => {
      if (event.code === held) release();
    };
    addEventListener("keydown", press);
    addEventListener("keyup", lift);
    addEventListener("blur", release);
    return () => {
      release();
      removeEventListener("keydown", press);
      removeEventListener("keyup", lift);
      removeEventListener("blur", release);
    };
  }, [session]);
}
