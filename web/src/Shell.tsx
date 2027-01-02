import {
  ChevronDown,
  ChevronRight,
  HeadphoneOff,
  Headphones,
  Lock,
  LogOut,
  Mic,
  MicOff,
  ScreenShare,
  ScreenShareOff,
  Settings as SettingsIcon,
  Users,
  Volume2,
  X,
} from "lucide-react";
import type { Participant } from "livekit-client";
import { type FormEvent, useEffect, useState } from "react";
import type { RoomSummary } from "./api.ts";
import { Chat } from "./Chat.tsx";
import { Settings } from "./Settings.tsx";
import type { Session } from "./session.ts";
import { chordLabel, useShortcuts } from "./shortcuts.ts";
import { Streams } from "./Streams.tsx";
import { useStore } from "./store.ts";
import { type ListedRoom, parseEntry, peopleIn, roomList } from "./text.ts";
import { Avatar, Dialog } from "./ui.tsx";

const LOBBY_REFRESH_MS = 3_000;
const ROOM_REFRESH_MS = 10_000;

export function Shell({
  session,
  onForget,
  onRecoveryCode,
}: {
  session: Session;
  onForget: () => void;
  onRecoveryCode: (code: string) => void;
}) {
  useStore(session);
  useShortcuts(session);
  const [asking, setAsking] = useState<RoomSummary>();
  const [settings, setSettings] = useState(false);
  const [people, setPeople] = useState(false);
  const inRoom = Boolean(session.roomName) && session.status !== "elsewhere";

  useEffect(() => {
    void session.refreshRooms();
    const timer = setInterval(
      () => {
        if (!document.hidden && !session.rejected) void session.refreshRooms();
      },
      inRoom ? ROOM_REFRESH_MS : LOBBY_REFRESH_MS,
    );
    return () => clearInterval(timer);
  }, [session, inRoom]);

  useEffect(() => {
    if (!inRoom) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    addEventListener("beforeunload", warn);
    return () => removeEventListener("beforeunload", warn);
  }, [inRoom]);

  useEffect(() => {
    document.title = inRoom ? `${session.title()} · Zenha` : "Zenha";
  });

  useEffect(() => {
    if (!people) return;
    const close = (event: KeyboardEvent) => event.key === "Escape" && setPeople(false);
    addEventListener("keydown", close);
    return () => removeEventListener("keydown", close);
  }, [people]);

  if (session.rejected && !inRoom) return <Rejected session={session} onForget={onForget} />;

  const rooms = roomList(session.rooms, session.preferences.expandedRooms, session.roomName);
  const enter = (room: RoomSummary) => {
    setPeople(false);
    if (session.roomName === room.name && inRoom) return;
    if (room.locked && !room.unlocked) setAsking(room);
    else void session.join(room.name);
  };

  return (
    <div className={`shell${inRoom ? " in-room" : ""}${people ? " show-people" : ""}`}>
      <aside className="rail" aria-label="Salas">
        <p className="brand">
          <img src="/zenha.svg" alt="" width="28" height="28" /> Zenha
          <button
            type="button"
            className="icon narrow"
            aria-label="Fechar"
            onClick={() => setPeople(false)}
          >
            <X />
          </button>
        </p>
        <nav>
          {rooms.map((listed) => (
            <RailRoom
              key={listed.room.name}
              session={session}
              listed={listed}
              onEnter={() => enter(listed.room)}
            />
          ))}
        </nav>
      </aside>
      {people && <div className="shade" onClick={() => setPeople(false)} aria-hidden="true" />}
      <main>
        {session.notice && (
          <div className="notice" role="status">
            <span>{session.notice}</span>
            <button
              type="button"
              className="icon"
              aria-label="Fechar aviso"
              onClick={() => session.setNotice(undefined)}
            >
              <X />
            </button>
          </div>
        )}
        {session.audioBlocked && (
          <div className="notice">
            <span>O navegador bloqueou o som desta página.</span>
            <button type="button" className="primary" onClick={() => void session.startAudio()}>
              <Volume2 /> Ativar som
            </button>
          </div>
        )}
        {session.status === "elsewhere" ? (
          <Elsewhere session={session} />
        ) : inRoom ? (
          <>
            <header className="room-head">
              <h1>{session.title()}</h1>
              <span className={`status ${session.status}`} role="status">
                {session.status === "connected"
                  ? "Conectado"
                  : session.status === "connecting"
                    ? "Conectando…"
                    : "Reconectando…"}
              </span>
              <button type="button" className="narrow" onClick={() => setPeople(true)}>
                <Users /> <span className="hidden">Pessoas na sala:</span>{" "}
                {session.room ? session.room.remoteParticipants.size + 1 : "…"}
              </button>
            </header>
            <Streams session={session} />
            <Chat key={session.roomName} session={session} />
          </>
        ) : (
          <Lobby session={session} rooms={rooms} onEnter={enter} />
        )}
      </main>
      <Controls session={session} inRoom={inRoom} onSettings={() => setSettings(true)} />
      {asking && (
        <Password session={session} room={asking} onClose={() => setAsking(undefined)} />
      )}
      {settings && (
        <Settings
          session={session}
          onClose={() => setSettings(false)}
          onForget={onForget}
          onRecoveryCode={(code) => {
            setSettings(false);
            onRecoveryCode(code);
          }}
        />
      )}
    </div>
  );
}

const names = new Intl.ListFormat("pt-BR", { type: "conjunction" });

const headcount = (count: number) => (count === 1 ? "1 pessoa" : `${count} pessoas`);

function occupancy(room: RoomSummary): string {
  if (room.participants.length) return names.format(room.participants);
  return room.participant_count === 0 ? "Ninguém aqui" : headcount(room.participant_count);
}

function Lobby({
  session,
  rooms,
  onEnter,
}: {
  session: Session;
  rooms: ListedRoom[];
  onEnter: (room: RoomSummary) => void;
}) {
  return (
    <section className="lobby">
      <h1>Quem está nas salas</h1>
      {!session.roomsLoaded && <p>Carregando as salas…</p>}
      {session.roomsLoaded && session.rooms.length === 0 && (
        <p>Este servidor ainda não tem salas.</p>
      )}
      <ul>
        {rooms.map(({ room, nested, children, hidden }) => (
          <li key={room.name} className={nested ? "nested" : undefined}>
            <div>
              <strong>{room.title || room.name}</strong>
              <span>{occupancy(room)}</span>
            </div>
            <span className="faces">
              {room.participants.slice(0, 4).map((name, index) => (
                <Avatar key={`${name}-${index}`} name={name} id={name} />
              ))}
            </span>
            {children > 0 && (
              <button
                type="button"
                className="inside"
                aria-expanded={session.preferences.expandedRooms.includes(room.name)}
                onClick={() => session.toggleRoomExpanded(room.name)}
              >
                {(children === 1 ? "1 sala" : `${children} salas`) +
                  (peopleIn(hidden) > 0 ? ` · ${headcount(peopleIn(hidden))}` : "")}
                <span className="hidden"> em {room.title || room.name}</span>
                {session.preferences.expandedRooms.includes(room.name) ? (
                  <ChevronDown />
                ) : (
                  <ChevronRight />
                )}
              </button>
            )}
            {room.locked && <Lock role="img" aria-label="Sala com senha" />}
            <button
              type="button"
              aria-label={`Entrar em ${room.title || room.name}`}
              onClick={() => onEnter(room)}
            >
              Entrar
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}

function RailRoom({
  session,
  listed: { room, nested, children, hidden },
  onEnter,
}: {
  session: Session;
  listed: ListedRoom;
  onEnter: () => void;
}) {
  const title = room.title || room.name;
  const expanded = session.preferences.expandedRooms.includes(room.name);
  const live = session.room && session.roomName === room.name ? session.room : undefined;
  const people = live
    ? [live.localParticipant, ...live.remoteParticipants.values()]
    : undefined;
  const unseen =
    (live || room.participants.length > 0 ? 0 : room.participant_count) +
    peopleIn(hidden);
  return (
    <section className={nested ? "nested" : undefined}>
      <div className="room-row">
        <button
          type="button"
          className="room"
          aria-current={live ? "true" : undefined}
          onClick={onEnter}
        >
          <span>{title}</span>
          {room.locked && <Lock role="img" aria-label="Sala com senha" />}
          {unseen > 0 && <small>{unseen}</small>}
        </button>
        {children > 0 && (
          <button
            type="button"
            className="icon"
            aria-expanded={expanded}
            aria-label={`Salas de ${title}`}
            title={expanded ? "Recolher salas" : "Mostrar salas"}
            onClick={() => session.toggleRoomExpanded(room.name)}
          >
            {expanded ? <ChevronDown /> : <ChevronRight />}
          </button>
        )}
      </div>
      {people ? (
        <ul>
          {people.map((person) => (
            <Person key={person.identity} session={session} person={person} />
          ))}
        </ul>
      ) : (
        <ul>
          {room.participants.map((name, index) => (
            <li key={`${name}-${index}`} className="person">
              <Avatar name={name} id={name} />
              <span>{name}</span>
              <VoiceState
                muted={room.voice?.[index]?.muted}
                deafened={room.voice?.[index]?.deafened}
              />
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function VoiceState({ muted, deafened }: { muted?: boolean; deafened?: boolean }) {
  return (
    <>
      {muted && <MicOff role="img" aria-label="Microfone mutado" />}
      {deafened && <HeadphoneOff role="img" aria-label="Não está ouvindo" />}
    </>
  );
}

function Person({ session, person }: { session: Session; person: Participant }) {
  const name = person.name || "Alguém";
  const row = (
    <>
      <Avatar name={name} id={person.identity} src={session.avatarOf(person)} />
      <span>{name}</span>
      <VoiceState muted={!person.isMicrophoneEnabled} deafened={session.isDeafened(person)} />
    </>
  );
  const className = `person${session.isSpeaking(person) ? " speaking" : ""}`;
  if (person.isLocal) return <li className={className}>{row}</li>;
  const volume = session.volume(person.identity);
  return (
    <li>
      <details>
        <summary className={className} title="Ajustar volume">
          {row}
        </summary>
        <label className="volume">
          <Volume2 aria-hidden="true" />
          <input
            type="range"
            min="0"
            max="100"
            value={volume}
            aria-label={`Volume de ${name}`}
            onChange={(event) => session.setVolume(person.identity, Number(event.target.value))}
          />
          <output>{volume}%</output>
        </label>
      </details>
    </li>
  );
}

const canShare = "mediaDevices" in navigator && "getDisplayMedia" in navigator.mediaDevices;

function Controls({
  session,
  inRoom,
  onSettings,
}: {
  session: Session;
  inRoom: boolean;
  onSettings: () => void;
}) {
  const silent = session.muted || session.listenOnly;
  const micLabel = session.deafened
    ? "Ativar microfone e voltar a ouvir"
    : silent
      ? "Ativar microfone"
      : "Mutar microfone";
  const connected = session.status === "connected";
  const share = session.sharing ? "Parar transmissão" : "Transmitir tela";
  const { pushToTalk, shortcuts } = session.preferences;
  return (
    <footer className="controls" aria-label="Controles">
      {inRoom && pushToTalk && (
        <button
          type="button"
          className={`talk${session.talking ? " active" : ""}`}
          disabled={!connected || silent}
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId);
            session.talk(true);
          }}
          onLostPointerCapture={() => session.talk(false)}
          onContextMenu={(event) => event.preventDefault()}
        >
          {session.talking
            ? "Falando"
            : shortcuts.talk
              ? `Segure ${chordLabel(shortcuts.talk)} para falar`
              : "Segure para falar"}
        </button>
      )}
      {inRoom && (
        <div className="call">
          {canShare && (
            <button
              type="button"
              aria-label={share}
              className={session.sharing ? "active" : undefined}
              disabled={!connected}
              onClick={() => void session.toggleShare()}
            >
              {session.sharing ? <ScreenShareOff /> : <ScreenShare />}
              <span>{share}</span>
            </button>
          )}
          <button
            type="button"
            className="danger"
            aria-label="Sair da sala"
            title="Sair da sala"
            onClick={() => void session.leave()}
          >
            <LogOut />
          </button>
        </div>
      )}
      <div className="self">
        <Avatar
          name={session.account.name}
          id={session.account.userId}
          src={session.room && session.avatarOf(session.room.localParticipant)}
        />
        <strong>{session.account.name}</strong>
        <button
          type="button"
          className={`icon${silent ? " off" : ""}`}
          aria-label={micLabel}
          title={micLabel}
          onClick={() => void session.toggleMuted()}
        >
          {silent ? <MicOff /> : <Mic />}
        </button>
        <button
          type="button"
          className={`icon${session.deafened ? " off" : ""}`}
          aria-label={session.deafened ? "Voltar a ouvir" : "Parar de ouvir"}
          title={session.deafened ? "Voltar a ouvir" : "Parar de ouvir"}
          onClick={() => session.toggleDeafened()}
        >
          {session.deafened ? <HeadphoneOff /> : <Headphones />}
        </button>
        <button
          type="button"
          className="icon"
          aria-label="Configurações"
          title="Configurações"
          onClick={onSettings}
        >
          <SettingsIcon />
        </button>
      </div>
    </footer>
  );
}

function Password({
  session,
  room,
  onClose,
}: {
  session: Session;
  room: RoomSummary;
  onClose: () => void;
}) {
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const password = String(new FormData(event.currentTarget).get("password"));
    setBusy(true);
    try {
      await session.unlock(room.name, password);
      onClose();
      void session.join(room.name);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Não deu para abrir a sala.");
      setBusy(false);
    }
  };
  return (
    <Dialog title={room.title || room.name} onClose={onClose}>
      <form onSubmit={submit}>
        <label>
          Senha da sala
          <input name="password" type="password" required autoComplete="off" autoFocus />
        </label>
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <div className="actions">
          <button type="submit" className="primary" disabled={busy}>
            Entrar
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function Elsewhere({ session }: { session: Session }) {
  const name = session.roomName;
  return (
    <section className="center">
      <h1>Você entrou nesta sala por outro dispositivo</h1>
      <p>A chamada parou aqui. Se você voltar por este navegador, ela para no outro.</p>
      <div className="actions">
        <button type="button" className="primary" onClick={() => name && void session.join(name)}>
          Usar aqui
        </button>
        <button type="button" onClick={() => void session.leave()}>
          Ver salas
        </button>
      </div>
    </section>
  );
}

function Rejected({ session, onForget }: { session: Session; onForget: () => void }) {
  if (session.rejected === "device") {
    return (
      <main className="entry">
        <section className="center">
          <h1>Este navegador foi desvinculado</h1>
          <p>Para usar sua conta aqui de novo, gere um link no app do PC.</p>
          <button type="button" className="primary" onClick={onForget}>
            Entrar de novo
          </button>
        </section>
      </main>
    );
  }
  return (
    <main className="entry">
      <form
        onSubmit={(event) => {
          event.preventDefault();
          const typed = String(new FormData(event.currentTarget).get("invite")).trim();
          session.setNotice(undefined);
          const { invite, rooms } = parseEntry(typed);
          session.setInvite(invite ?? typed, rooms);
        }}
      >
        <h1>O convite mudou</h1>
        <p>Sua conta continua aqui. Peça o convite novo para quem cuida do servidor.</p>
        <label>
          Convite novo
          <input name="invite" required autoComplete="off" autoCapitalize="none" />
        </label>
        <button type="submit" className="primary">
          Entrar
        </button>
      </form>
    </main>
  );
}
