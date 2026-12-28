import type { RoomSummary } from "./api.ts";

export const MAX_TEXT = 2000;
const MAX_DATE_MS = 8.64e15;

export type Segment = { text: string; url?: string };

export type Connect = { command: string; url: string };

export type WebhookPost = {
  id: string;
  name: string;
  sent_at_unix_ms: number;
  content?: string;
  embeds?: {
    title?: string;
    url?: string;
    description?: string;
    fields?: { name: string; value: string }[];
  }[];
};

export type Summary =
  | { kind: "lobby"; nick?: string; url: string }
  | { kind: "match"; teams: [string, string]; map?: string; connect: Connect };

const LINK =
  /\[([^[\]\n]+)\]\(((?:https:\/\/|steam:\/\/connect\/)[^\s)]+)\)|(?<![\p{L}\p{N}])(?:https:\/\/|steam:\/\/connect\/)\S+/gu;

export function segments(text: string): Segment[] {
  const out: Segment[] = [];
  let start = 0;
  for (const match of text.matchAll(LINK)) {
    const label = match[1];
    const url = match[2] ?? match[0].replace(/[.,;:!?)\]'"]+$/, "");
    if (/^(https:\/\/|steam:\/\/connect\/)$/.test(url)) continue;
    if (match.index > start) out.push({ text: text.slice(start, match.index) });
    out.push({ text: label ?? url, url });
    start = match.index + (label ? match[0].length : url.length);
  }
  if (start < text.length) out.push({ text: text.slice(start) });
  return out;
}

export function connectCommand(text: string): Connect | undefined {
  const match = /(?<![\p{L}\p{N}])connect\s+([\w.:[\]-]+);\s*password (\S+)/u.exec(text);
  if (!match) return undefined;
  const [, host, password] = match;
  return {
    command: `connect ${host};password ${password}`,
    url: `steam://connect/${host}/${password}`,
  };
}

const fieldNamed = (name: string, expected: string) =>
  name.trim().replace(/:$/, "").trim().toLowerCase() === expected;

export function summary(post: WebhookPost): Summary | undefined {
  const embeds = post.embeds ?? [];
  for (const { fields = [] } of embeds) {
    const teams = fields.filter((f) => f.name.startsWith("Time ")).map((f) => f.name);
    const connect = fields.map((f) => connectCommand(f.value)).find(Boolean);
    const [first, second] = teams;
    if (first && second && teams.length === 2 && connect) {
      const map = fields.find((f) => fieldNamed(f.name, "mapa"))?.value.trim();
      return { kind: "match", teams: [first, second], map: map || undefined, connect };
    }
  }
  for (const { url, title, fields = [] } of embeds) {
    if (!url || !URL.canParse(url)) continue;
    const parsed = new URL(url);
    if (parsed.protocol !== "https:" || parsed.hostname !== "gamersclub.com.br") continue;
    const admin = fields.find((f) => fieldNamed(f.name, "admin da sala"));
    if (admin || title?.toLowerCase().includes("lobby")) {
      return { kind: "lobby", nick: admin?.value.split(" | ")[0]?.trim() || undefined, url };
    }
  }
  return undefined;
}

export type Entry = { invite?: string; link?: string; rooms?: string };

export function parseEntry(raw: string): Entry {
  const text = raw.trim();
  const query = text.startsWith("zenha://entrar?")
    ? text.slice("zenha://entrar?".length)
    : text.slice(text.indexOf("#") + 1);
  const params = new URLSearchParams(query.replaceAll("+", "%2B"));
  return {
    invite: params.get("senha") || undefined,
    link: params.get("vincular") || undefined,
    rooms: params.get("salas") || undefined,
  };
}

export const inviteLink = (origin: string, invite: string, rooms?: string) =>
  `${origin}/#senha=${encodeURIComponent(invite)}${rooms ? `&salas=${encodeURIComponent(rooms)}` : ""}`;

export function invitableRooms(rooms: RoomSummary[]): RoomSummary[] {
  const member = (room?: RoomSummary) => Boolean(room?.locked && room.unlocked);
  return rooms.filter(
    (room) => member(room) && !member(rooms.find(({ name }) => name === room.parent)),
  );
}

export type ListedRoom = {
  room: RoomSummary;
  nested: boolean;
  children: number;
  hidden: RoomSummary[];
};

export function roomList(
  rooms: RoomSummary[],
  expanded: string[],
  current?: string,
): ListedRoom[] {
  const parents = new Set(rooms.filter(({ parent }) => !parent).map(({ name }) => name));
  const isTop = ({ parent }: RoomSummary) => !parent || !parents.has(parent);
  return rooms.filter(isTop).flatMap((room) => {
    const children = rooms.filter((child) => !isTop(child) && child.parent === room.name);
    const hidden = expanded.includes(room.name)
      ? []
      : children.filter(({ name }) => name !== current);
    return [
      { room, nested: false, children: children.length, hidden },
      ...children
        .filter((child) => !hidden.includes(child))
        .map((child) => ({ room: child, nested: true, children: 0, hidden: [] })),
    ];
  });
}

export const withoutPerson = (rooms: RoomSummary[], left: string, person: string): RoomSummary[] =>
  rooms.map((room) => {
    const index = room.name === left ? room.participants.indexOf(person) : -1;
    if (index < 0) return room;
    return {
      ...room,
      participants: room.participants.filter((_, at) => at !== index),
      voice: room.voice?.filter((_, at) => at !== index),
      participant_count: room.participant_count - 1,
    };
  });

export const peopleIn = (rooms: RoomSummary[]) =>
  rooms.reduce((sum, { participant_count }) => sum + participant_count, 0);

const IMAGE_TYPES: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
};

export const validTime = (value: unknown): number =>
  typeof value === "number" && Math.abs(value) <= MAX_DATE_MS ? value : Date.now();

export function safeMime(name: string): string {
  const extension = name.split(".").pop()?.toLowerCase() ?? "";
  return IMAGE_TYPES[extension] ?? "application/octet-stream";
}

export function formatSize(bytes: number): string {
  const [value, unit] = bytes >= 1024 * 1024 ? [bytes / 1024 / 1024, "MB"] : [bytes / 1024, "KB"];
  return `${value.toLocaleString("pt-BR", { maximumFractionDigits: 1 })} ${unit}`;
}
