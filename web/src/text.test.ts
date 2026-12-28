import { describe, expect, test } from "bun:test";
import {
  connectCommand,
  invitableRooms,
  inviteLink,
  parseEntry,
  roomList,
  safeMime,
  segments,
  summary,
  validTime,
  withoutPerson,
} from "./text.ts";

describe("segments", () => {
  test("links only https and steam, without trailing punctuation", () => {
    expect(segments("veja https://a.com/x, ok")).toEqual([
      { text: "veja " },
      { text: "https://a.com/x", url: "https://a.com/x" },
      { text: ", ok" },
    ]);
    expect(segments("javascript:alert(1) http://a.com")).toEqual([
      { text: "javascript:alert(1) http://a.com" },
    ]);
  });

  test("reads markdown links and rejects unsafe ones", () => {
    expect(segments("[entrar](steam://connect/1.2.3.4:27015/xyz)")).toEqual([
      { text: "entrar", url: "steam://connect/1.2.3.4:27015/xyz" },
    ]);
    expect(segments("[x](javascript:alert(1))")[0]?.url).toBeUndefined();
  });
});

const CONNECT = "connect 1.2.3.4:27015;password xyz \n[Conectar](steam://connect/1.2.3.4:27015/xyz)";

test("connect command keeps host and password", () => {
  expect(connectCommand(CONNECT)).toEqual({
    command: "connect 1.2.3.4:27015;password xyz",
    url: "steam://connect/1.2.3.4:27015/xyz",
  });
  expect(connectCommand("connect a b")).toBeUndefined();
});

test("summary recognizes a match and a lobby", () => {
  const base = { id: "1", name: "Gamers Club", sent_at_unix_ms: 1 };
  expect(
    summary({
      ...base,
      embeds: [
        {
          fields: [
            { name: "Time ana - 15", value: "ana" },
            { name: "Time bia - 17", value: "bia" },
            { name: "IP da partida:", value: CONNECT },
            { name: "Mapa:", value: "de_mirage" },
          ],
        },
      ],
    }),
  ).toMatchObject({ kind: "match", teams: ["Time ana - 15", "Time bia - 17"], map: "de_mirage" });
  const lobby = (url: string) =>
    summary({ ...base, embeds: [{ url, fields: [{ name: "Admin da sala:", value: "ana | 15" }] }] });
  expect(lobby("https://gamersclub.com.br/j/1")).toMatchObject({ kind: "lobby", nick: "ana" });
  expect(lobby("https://gamersclub.com.br.evil.com/j/1")).toBeUndefined();
});

test("entry links from the app and from the browser", () => {
  expect(parseEntry("zenha://entrar?servidor=https%3A%2F%2Fa.com&senha=a%20%26%2B")).toEqual({
    invite: "a &+",
    link: undefined,
  });
  expect(parseEntry("https://a.com/#senha=abc%25&vincular=ABCDE-FGHJK")).toEqual({
    invite: "abc%",
    link: "ABCDE-FGHJK",
  });
  expect(parseEntry("SERRA-42")).toEqual({ invite: undefined, link: undefined });
});

test("a time that no calendar can show becomes now", () => {
  expect(validTime(1_700_000_000_000)).toBe(1_700_000_000_000);
  for (const value of [1e300, -1e300, 8.64e15 + 1, Number.POSITIVE_INFINITY, Number.NaN, "5", undefined]) {
    expect(Math.abs(validTime(value) - Date.now())).toBeLessThan(1000);
  }
});

test("received files never get an executable type", () => {
  expect(safeMime("a.PNG")).toBe("image/png");
  expect(safeMime("a.svg")).toBe("application/octet-stream");
  expect(safeMime("a.html")).toBe("application/octet-stream");
});

test("rooms go in the invite link and come back", () => {
  const link = inviteLink("https://a.com", "a b", "geral.17.ab,jogos.17.cd");
  expect(link).toBe("https://a.com/#senha=a%20b&salas=geral.17.ab%2Cjogos.17.cd");
  expect(parseEntry(link)).toEqual({ invite: "a b", rooms: "geral.17.ab,jogos.17.cd" });
  expect(parseEntry(inviteLink("https://a.com", "x")).rooms).toBeUndefined();
});

test("child rooms come right after their parent, whatever order the server sends", () => {
  const room = (name: string, parent?: string) => ({
    name,
    parent,
    participants: [],
    participant_count: 0,
  });
  const rooms = [
    room("stream"),
    room("bar"),
    room("mix", "stream"),
    room("orfa", "sumiu"),
    room("time-1", "bar"),
    room("neta", "mix"),
  ];
  const listed = (expanded: string[], current?: string) =>
    roomList(rooms, expanded, current).map(
      ({ room, nested, hidden }) =>
        `${nested ? "> " : ""}${room.name}${hidden.map(({ name }) => ` -${name}`).join("")}`,
    );
  expect(listed(["stream", "bar"])).toEqual([
    "stream",
    "> mix",
    "bar",
    "> time-1",
    "orfa",
    "neta",
  ]);
  expect(listed([])).toEqual(["stream -mix", "bar -time-1", "orfa", "neta"]);
  expect(listed([], "mix")).toEqual(["stream", "> mix", "bar -time-1", "orfa", "neta"]);
  expect(roomList(rooms, []).map(({ children }) => children)).toEqual([1, 1, 0, 0]);
});

test("only private rooms the user is in can be added, without the ones a parent opens", () => {
  const room = (name: string, unlocked?: boolean, parent?: string) => ({
    name,
    parent,
    locked: unlocked !== undefined,
    unlocked,
    participants: [],
    participant_count: 0,
  });
  const rooms = [room("geral"), room("vip", true), room("filha", true, "vip"), room("x", false)];
  expect(invitableRooms([...rooms, room("solta", true, "geral")]).map(({ name }) => name)).toEqual([
    "vip",
    "solta",
  ]);
});

test("leaving a room takes only one person off that room", () => {
  const room = (name: string) => ({
    name,
    participants: ["Ana", "Bia", "Bia"],
    voice: [{}, { muted: true }, {}],
    participant_count: 3,
  });
  expect(withoutPerson([room("geral"), room("jogos")], "geral", "Bia")).toEqual([
    { name: "geral", participants: ["Ana", "Bia"], voice: [{}, {}], participant_count: 2 },
    room("jogos"),
  ]);
  expect(withoutPerson([room("geral")], "geral", "Caio")).toEqual([room("geral")]);
});
