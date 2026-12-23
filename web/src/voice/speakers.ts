const SPEAKING_LEVEL = 0.01;
const HANGOVER_MS = 300;

export function voiceLevel(report?: Iterable<[string, { type: string; audioLevel?: number }]>) {
  let level = 0;
  for (const [, { type, audioLevel }] of report ?? []) {
    if (type === "media-source" || type === "inbound-rtp") level = Math.max(level, audioLevel ?? 0);
  }
  return level;
}

/** Voice turns a person on at once; silence turns them off after a short hangover. */
export class Speakers {
  #heard = new Map<string, number>();
  #speaking = new Set<string>();

  has(identity: string) {
    return this.#speaking.has(identity);
  }

  update(levels: [string, number][], now: number): boolean {
    for (const [identity, level] of levels) {
      if (level >= SPEAKING_LEVEL) this.#heard.set(identity, now);
    }
    const before = this.#speaking;
    this.#speaking = new Set(
      levels
        .map(([identity]) => identity)
        .filter((identity) => now - (this.#heard.get(identity) ?? -HANGOVER_MS) < HANGOVER_MS),
    );
    return [...this.#speaking].join() !== [...before].join();
  }
}
