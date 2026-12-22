import { Maximize, Volume2, X } from "lucide-react";
import { type RemoteParticipant, Track } from "livekit-client";
import { useEffect, useRef } from "react";
import type { Session } from "./session.ts";

type IphoneVideo = HTMLVideoElement & { webkitEnterFullscreen?: () => void };

export function Streams({ session }: { session: Session }) {
  const sharing = [...(session.room?.remoteParticipants.values() ?? [])].filter((person) =>
    person.getTrackPublication(Track.Source.ScreenShare),
  );
  const watched = sharing.find((person) => person.identity === session.watching);
  const waiting = sharing.filter((person) => person !== watched);
  return (
    <>
      {(session.sharing || waiting.length > 0) && (
        <ul className="streams">
          {session.sharing && (
            <li>
              <span className="live">Ao vivo</span>
              <span>Você está transmitindo</span>
              <button type="button" onClick={() => void session.toggleShare()}>
                Parar
              </button>
            </li>
          )}
          {waiting.map((person) => (
            <li key={person.identity}>
              <span className="live">Ao vivo</span>
              <span>{person.name || "Alguém"} está transmitindo</span>
              <button
                type="button"
                className="primary"
                aria-label={`Assistir ${person.name || "Alguém"}`}
                onClick={() => session.watch(person.identity)}
              >
                Assistir
              </button>
            </li>
          ))}
        </ul>
      )}
      {watched && <Stage key={watched.identity} session={session} person={watched} />}
    </>
  );
}

function Stage({ session, person }: { session: Session; person: RemoteParticipant }) {
  const stage = useRef<HTMLElement>(null);
  const video = useRef<IphoneVideo>(null);
  const track = person.getTrackPublication(Track.Source.ScreenShare)?.videoTrack;
  const hasSound = Boolean(person.getTrackPublication(Track.Source.ScreenShareAudio));
  const name = person.name || "Alguém";
  const key = `share:${person.identity}`;
  const volume = session.volume(key);

  useEffect(() => {
    const element = video.current;
    if (!track || !element) return;
    track.attach(element);
    return () => void track.detach(element);
  }, [track]);

  const fullscreen = () => {
    if (document.fullscreenElement) void document.exitFullscreen();
    else if (stage.current?.requestFullscreen) void stage.current.requestFullscreen();
    else video.current?.webkitEnterFullscreen?.();
  };

  return (
    <section className="stage" ref={stage} aria-label={`Tela de ${name}`}>
      <video ref={video} autoPlay playsInline muted onDoubleClick={fullscreen} />
      {!track && <p>Abrindo a transmissão…</p>}
      <div className="stage-bar">
        <strong>Tela de {name}</strong>
        {hasSound && (
          <label className="volume">
            <Volume2 aria-hidden="true" />
            <input
              type="range"
              min="0"
              max="100"
              value={volume}
              aria-label="Volume da transmissão"
              onChange={(event) => session.setVolume(key, Number(event.target.value))}
            />
          </label>
        )}
        <button
          type="button"
          className="icon"
          aria-label="Tela cheia"
          title="Tela cheia"
          onClick={fullscreen}
        >
          <Maximize />
        </button>
        <button
          type="button"
          aria-label="Parar de assistir"
          onClick={() => session.watch(undefined)}
        >
          <X /> <span>Parar de assistir</span>
        </button>
      </div>
    </section>
  );
}
