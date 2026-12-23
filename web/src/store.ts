import { useSyncExternalStore } from "react";
import type { Account } from "./api.ts";
import type { Shortcuts } from "./shortcuts.ts";

export class Store {
  #listeners = new Set<() => void>();
  #version = 0;

  protected changed() {
    this.#version += 1;
    for (const listener of this.#listeners) listener();
  }

  subscribe = (listener: () => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  version = () => this.#version;
}

export function useStore(store: Store) {
  useSyncExternalStore(store.subscribe, store.version);
}

export type NoiseMode = "enhanced" | "reduced" | "off";

export type Preferences = {
  microphone?: string;
  speaker?: string;
  noise: NoiseMode;
  gate: boolean;
  gateDb: number;
  echoCancellation: boolean;
  pushToTalk: boolean;
  shortcuts: Shortcuts;
  mutedOnJoin: boolean;
  sounds: boolean;
  volumes: Record<string, number>;
  collapsedRooms: string[];
};

function read<T>(key: string): T | undefined {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null") ?? undefined;
  } catch {
    return undefined;
  }
}

const write = (key: string, value: unknown) => localStorage.setItem(key, JSON.stringify(value));

export const loadAccount = () => read<Account>("zenha.account");
export const saveAccount = (account: Account) => write("zenha.account", account);
export const loadRoomKeys = () => read<Record<string, string>>("zenha.room-keys") ?? {};
export const saveRoomKeys = (keys: Record<string, string>) => write("zenha.room-keys", keys);
export const forgetAccount = () => {
  localStorage.removeItem("zenha.account");
  localStorage.removeItem("zenha.room-keys");
};
export const loadPreferences = (): Preferences => ({
  noise: "enhanced",
  gate: true,
  gateDb: -45,
  echoCancellation: true,
  pushToTalk: false,
  shortcuts: {},
  mutedOnJoin: false,
  sounds: true,
  volumes: {},
  collapsedRooms: [],
  ...read<Partial<Preferences>>("zenha.preferences"),
});
export const savePreferences = (preferences: Preferences) =>
  write("zenha.preferences", preferences);
