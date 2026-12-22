import { useSyncExternalStore } from "react";
import type { Account } from "./api.ts";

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

export type Preferences = {
  microphone?: string;
  noiseSuppression: boolean;
  echoCancellation: boolean;
  volumes: Record<string, number>;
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
  noiseSuppression: true,
  echoCancellation: true,
  volumes: {},
  ...read<Partial<Preferences>>("zenha.preferences"),
});
export const savePreferences = (preferences: Preferences) =>
  write("zenha.preferences", preferences);
