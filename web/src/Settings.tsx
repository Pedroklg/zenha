import { type FormEvent, type ReactNode, useEffect, useState } from "react";
import {
  createRoomInvite,
  type Device,
  devices as fetchDevices,
  newRecoveryCode,
  personalHook,
} from "./api.ts";
import { canPickSpeaker } from "./cues.ts";
import type { Session } from "./session.ts";
import { chordLabel, chordOf, type ShortcutAction } from "./shortcuts.ts";
import { type NoiseMode, useStore } from "./store.ts";
import { invitableRooms, inviteLink } from "./text.ts";
import { Avatar, CopyButton, Dialog } from "./ui.tsx";

const lastUsed = new Intl.DateTimeFormat("pt-BR", { dateStyle: "medium" });
const messageOf = (failure: unknown) =>
  failure instanceof Error ? failure.message : "Algo deu errado. Tente de novo.";

const TABS = { audio: "Áudio", keys: "Atalhos", profile: "Perfil", general: "Geral" };
type Tab = keyof typeof TABS;

export function Settings({
  session,
  onClose,
  onForget,
  onRecoveryCode,
}: {
  session: Session;
  onClose: () => void;
  onForget: () => void;
  onRecoveryCode: (code: string) => void;
}) {
  useStore(session);
  const [tab, setTab] = useState<Tab>("audio");
  return (
    <Dialog title="Configurações" onClose={onClose}>
      <div className="tabs">
        {Object.entries(TABS).map(([key, label]) => (
          <button
            key={key}
            type="button"
            className={`tab-${key}`}
            aria-pressed={tab === key}
            onClick={() => setTab(key as Tab)}
          >
            {label}
          </button>
        ))}
      </div>
      {tab === "audio" && <Audio session={session} />}
      {tab === "keys" && <Keys session={session} />}
      {tab === "profile" && (
        <Profile session={session} onForget={onForget} onRecoveryCode={onRecoveryCode} />
      )}
      {tab === "general" && <General session={session} />}
    </Dialog>
  );
}

function Failure({ children }: { children?: string }) {
  return (
    children && (
      <p className="error" role="alert">
        {children}
      </p>
    )
  );
}

function Switch({
  label,
  hint,
  checked,
  onChange,
}: {
  label: string;
  hint?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="switch">
      <span>
        {label}
        {hint && <small>{hint}</small>}
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
      />
    </label>
  );
}

function DevicePicker({
  label,
  devices,
  value,
  onChange,
  children,
}: {
  label: string;
  devices: MediaDeviceInfo[];
  value?: string;
  onChange: (id?: string) => void;
  children?: ReactNode;
}) {
  return (
    <label>
      {label}
      <select
        value={value ?? ""}
        onChange={(event) => onChange(event.target.value || undefined)}
      >
        <option value="">Padrão do sistema</option>
        {devices
          .filter(({ deviceId }) => !["", "default", "communications"].includes(deviceId))
          .map(({ deviceId, label: name }) => (
            <option key={deviceId} value={deviceId}>
              {name}
            </option>
          ))}
      </select>
      {children}
    </label>
  );
}

const NOISE: Record<NoiseMode, [name: string, hint: string]> = {
  enhanced: ["Reforçada (padrão)", "Remove teclado, ruído de fundo e parte de vozes distantes."],
  reduced: ["Reduzida", "Supressão do navegador: mais leve, usa menos processador."],
  off: ["Desligada", "Envia o som do microfone sem supressão de ruído."],
};

function Audio({ session }: { session: Session }) {
  const { preferences } = session;
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  useEffect(() => {
    const refresh = async () => {
      const all = (await navigator.mediaDevices?.enumerateDevices()) ?? [];
      setDevices(all.filter((device) => device.label));
    };
    void refresh();
    navigator.mediaDevices?.addEventListener("devicechange", refresh);
    return () => navigator.mediaDevices?.removeEventListener("devicechange", refresh);
  }, []);
  const microphones = devices.filter((device) => device.kind === "audioinput");

  return (
    <>
      <DevicePicker
        label="Microfone"
        devices={microphones}
        value={preferences.microphone}
        onChange={(microphone) => void session.applyMicrophone({ microphone })}
      >
        {microphones.length === 0 && (
          <small>Entre em uma sala e permita o microfone para ver a lista.</small>
        )}
      </DevicePicker>
      {canPickSpeaker && (
        <DevicePicker
          label="Saída de som"
          devices={devices.filter((device) => device.kind === "audiooutput")}
          value={preferences.speaker}
          onChange={(speaker) => void session.setSpeaker(speaker)}
        />
      )}
      <label>
        Supressão de ruído
        <select
          value={preferences.noise}
          onChange={(event) =>
            void session.applyMicrophone({ noise: event.target.value as NoiseMode })
          }
        >
          {Object.entries(NOISE).map(([mode, [name]]) => (
            <option key={mode} value={mode}>
              {name}
            </option>
          ))}
        </select>
        <small>{NOISE[preferences.noise][1]}</small>
      </label>
      {preferences.noise !== "off" && (
        <>
          <Switch
            label="Porta de ruído"
            hint="Corta o som abaixo da marca da sensibilidade."
            checked={preferences.gate}
            onChange={(gate) => session.setGate({ gate })}
          />
          <Sensitivity session={session} />
        </>
      )}
      <Switch
        label="Cancelamento de eco"
        hint="Ligue se você usa caixa de som. Com fone não precisa."
        checked={preferences.echoCancellation}
        onChange={(echoCancellation) => void session.applyMicrophone({ echoCancellation })}
      />
      <label>
        Quando transmitir a voz
        <select
          value={preferences.pushToTalk ? "talk" : "voice"}
          onChange={(event) => session.setPushToTalk(event.target.value === "talk")}
        >
          <option value="voice">Detecção de voz</option>
          <option value="talk">Push-to-talk</option>
        </select>
        {preferences.pushToTalk && (
          <small>Segure o botão da sala, ou a tecla da aba Atalhos, para falar.</small>
        )}
      </label>
    </>
  );
}

const QUIETEST = -70;
const LOUDEST = -20;

function Sensitivity({ session }: { session: Session }) {
  useStore(session.meter);
  const { gate, gateDb } = session.preferences;
  const reading = session.silent ? undefined : session.meter.reading;
  const status = !session.room
    ? "Entre em uma sala para ver o nível do microfone."
    : session.silent || session.listenOnly
      ? "Microfone desligado."
      : !reading
        ? "Aguardando sinal do microfone…"
        : reading.open
          ? "Passando"
          : "Cortado";
  const level = ((reading?.level ?? QUIETEST) - QUIETEST) / (LOUDEST - QUIETEST);
  return (
    <div className="sensitivity">
      <label htmlFor="sensitivity">Sensibilidade do microfone</label>
      <div className="meter">
        <span
          className={reading?.open ? "passing" : undefined}
          style={{ transform: `scaleX(${Math.min(1, Math.max(0, level))})` }}
        />
        <input
          id="sensitivity"
          type="range"
          min={QUIETEST}
          max={LOUDEST}
          value={gateDb}
          disabled={!gate}
          aria-valuetext={`${gateDb} dB`}
          onChange={(event) => session.setGate({ gateDb: Number(event.target.value) })}
        />
      </div>
      <div className="ends">
        <small>Pega tudo</small>
        <small className="reading">{status}</small>
        <small>Só fala alta</small>
      </div>
    </div>
  );
}

const ACTIONS: Record<ShortcutAction, string> = {
  mute: "Mutar microfone",
  deafen: "Parar de ouvir",
  talk: "Push-to-talk",
};

function Keys({ session }: { session: Session }) {
  const { shortcuts, pushToTalk } = session.preferences;
  const [capturing, setCapturing] = useState<ShortcutAction>();
  const save = (action: ShortcutAction, chord?: string) => {
    const others = Object.entries(shortcuts).filter(([, used]) => used !== chord);
    session.updatePreferences({ shortcuts: { ...Object.fromEntries(others), [action]: chord } });
    setCapturing(undefined);
  };
  return (
    <>
      <p>Funcionam só com a aba do Zenha em foco. No app para Windows eles valem em qualquer jogo.</p>
      <ul className="rows">
        {(Object.keys(ACTIONS) as ShortcutAction[]).map((action) => {
          const chord = shortcuts[action];
          return (
            <li key={action}>
              <div>
                <strong>{ACTIONS[action]}</strong>
                <span>{chord ? chordLabel(chord) : "Nenhum"}</span>
              </div>
              <button
                type="button"
                className={capturing === action ? "active" : undefined}
                aria-label={`Alterar atalho: ${ACTIONS[action]}`}
                onClick={() => setCapturing(action)}
                onBlur={() => setCapturing(undefined)}
                onKeyDown={(event) => {
                  if (capturing !== action || event.key === "Tab") return;
                  event.preventDefault();
                  event.stopPropagation();
                  const pressed = chordOf(event);
                  if (event.key === "Escape") setCapturing(undefined);
                  else if (pressed) save(action, pressed);
                }}
              >
                {capturing === action ? "Aperte a tecla…" : "Alterar"}
              </button>
              {chord && (
                <button
                  type="button"
                  className="quiet"
                  aria-label={`Remover atalho: ${ACTIONS[action]}`}
                  onClick={() => save(action)}
                >
                  Remover
                </button>
              )}
            </li>
          );
        })}
      </ul>
      {!pushToTalk && <p>A tecla de push-to-talk só vale com esse modo ligado na aba Áudio.</p>}
    </>
  );
}

function Profile({
  session,
  onForget,
  onRecoveryCode,
}: {
  session: Session;
  onForget: () => void;
  onRecoveryCode: (code: string) => void;
}) {
  const [devices, setDevices] = useState<Device[]>();
  const [confirming, setConfirming] = useState<string>();
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const me = session.room?.localParticipant;
  const picture = me && session.avatarOf(me);

  const attempt = async (work: () => Promise<void>) => {
    setError(undefined);
    setBusy(true);
    try {
      await work();
      setConfirming(undefined);
    } catch (failure) {
      setError(messageOf(failure));
    } finally {
      setBusy(false);
    }
  };
  const load = (unlink?: string) =>
    attempt(async () => {
      const response = await fetchDevices(session.account, unlink);
      setDevices(response.devices);
      if (response.new_code) onRecoveryCode(response.new_code);
    });
  useEffect(() => void load(), []);

  const rename = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const name = String(new FormData(event.currentTarget).get("name")).trim();
    if (name) void session.rename(name);
  };
  const confirm = (what: string, work: () => void) => ({
    className: confirming === what ? "danger" : undefined,
    onClick: () => (confirming === what ? work() : setConfirming(what)),
  });

  return (
    <>
      <div className="photo">
        <Avatar name={session.account.name} id={session.account.userId} src={picture} />
        <label className="button" aria-disabled={!me || busy}>
          Escolher foto
          <input
            type="file"
            className="hidden"
            accept="image/png,image/jpeg,image/webp"
            disabled={!me || busy}
            onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (file) void attempt(() => session.setAvatar(file));
            }}
          />
        </label>
        {picture && (
          <button
            type="button"
            className="quiet"
            disabled={busy}
            onClick={() => void attempt(() => session.setAvatar())}
          >
            Remover foto
          </button>
        )}
      </div>
      {!me && <p>Entre em uma sala para mudar a foto.</p>}
      <form className="inline" onSubmit={rename}>
        <label>
          Seu nome
          <input name="name" required maxLength={32} defaultValue={session.account.name} />
        </label>
        <button type="submit">Salvar</button>
      </form>
      <Failure>{error}</Failure>

      <h3>Aparelhos</h3>
      <p>
        Para vincular outro, abra o app do PC em Configurações, Dispositivos e clique em “Gerar
        link”.
      </p>
      {!devices && !error && <p>Carregando…</p>}
      <ul className="rows">
        {devices?.map((device) => (
          <li key={device.id}>
            <div>
              <strong>{device.current ? "Este navegador" : device.last_name || "Aparelho"}</strong>
              <span>
                {device.current
                  ? "Em uso agora"
                  : `Usado em ${lastUsed.format(device.last_used_unix_ms)}`}
              </span>
            </div>
            {!device.current && (
              <button type="button" {...confirm(device.id, () => void load(device.id))}>
                {confirming === device.id ? "Confirmar" : "Desvincular"}
              </button>
            )}
          </li>
        ))}
      </ul>
      {devices?.some((device) => device.id === confirming) && (
        <p>Desvincular também troca seu código de recuperação.</p>
      )}

      <h3>Conta</h3>
      {confirming === "code" && (
        <p>O código antigo deixa de valer na hora. Guarde o novo assim que ele aparecer.</p>
      )}
      {confirming === "self" && (
        <p>Para voltar, você vai precisar de um link do PC ou do código de recuperação.</p>
      )}
      <div className="stack">
        <button
          type="button"
          disabled={busy}
          {...confirm("code", () =>
            attempt(async () => {
              const { recovery_code } = await newRecoveryCode(session.account);
              onRecoveryCode(recovery_code);
            }),
          )}
        >
          {confirming === "code" ? "Confirmar troca do código" : "Gerar novo código de recuperação"}
        </button>
        <button type="button" {...confirm("self", onForget)}>
          {confirming === "self" ? "Confirmar saída" : "Sair da conta neste navegador"}
        </button>
      </div>
    </>
  );
}

function Invite({ session }: { session: Session }) {
  const [picked, setPicked] = useState<string[]>([]);
  const [created, setCreated] = useState<{ key: string; code?: string; error?: string }>();
  const [attempt, setAttempt] = useState(0);
  const rooms = invitableRooms(session.rooms);
  const chosen = rooms.map(({ name }) => name).filter((name) => picked.includes(name));
  const key = chosen.join();
  const current = created?.key === key ? created : undefined;

  // The code is ready before the click: Safari only copies synchronously.
  useEffect(() => {
    if (!key) return;
    let stale = false;
    setCreated(undefined);
    createRoomInvite(session.account, key.split(",")).then(
      ({ code }) => stale || setCreated({ key, code }),
      (failure) => stale || setCreated({ key, error: messageOf(failure) }),
    );
    return () => {
      stale = true;
    };
  }, [key, attempt]);

  return (
    <>
      <h3>Convite</h3>
      <p>Quem abrir o link entra neste servidor. Mande só para os seus amigos.</p>
      {rooms.length > 0 && (
        <>
          <p>
            Você pode incluir salas privadas: quem entrar com o link vira membro das salas marcadas,
            sem precisar da senha. Vale por 7 dias ou até a senha da sala mudar.
          </p>
          {rooms.map(({ name, title }) => (
            <Switch
              key={name}
              label={title || name}
              checked={picked.includes(name)}
              onChange={(on) =>
                setPicked(on ? [...picked, name] : picked.filter((other) => other !== name))
              }
            />
          ))}
        </>
      )}
      {current?.error && (
        <>
          <Failure>{current.error}</Failure>
          <button type="button" onClick={() => setAttempt(attempt + 1)}>
            Tentar de novo
          </button>
        </>
      )}
      <CopyButton
        text={inviteLink(location.origin, session.account.invite, current?.code)}
        label="Copiar link"
        disabled={chosen.length > 0 && !current?.code}
      />
    </>
  );
}

function General({ session }: { session: Session }) {
  const { preferences } = session;
  const [hook, setHook] = useState<string>();
  const [error, setError] = useState<string>();
  const load = async () => {
    setError(undefined);
    try {
      const { path } = await personalHook(session.account);
      setHook(new URL(path, location.origin).href);
    } catch (failure) {
      setError(messageOf(failure));
    }
  };
  useEffect(() => void load(), []);
  return (
    <>
      <Switch
        label="Entrar com o microfone desligado"
        checked={preferences.mutedOnJoin}
        onChange={(mutedOnJoin) => session.updatePreferences({ mutedOnJoin })}
      />
      <Switch
        label="Sons de entrada e saída"
        checked={preferences.sounds}
        onChange={(sounds) => session.updatePreferences({ sounds })}
      />

      <Invite session={session} />

      <h3>Gamers Club</h3>
      {hook ? (
        <div className="inline">
          <label>
            Sua URL pessoal
            <input readOnly value={hook} onFocus={(event) => event.target.select()} />
          </label>
          <CopyButton text={hook} label="Copiar" />
        </div>
      ) : error ? (
        <>
          <Failure>{error}</Failure>
          <button type="button" onClick={() => void load()}>
            Tentar de novo
          </button>
        </>
      ) : (
        <p>Carregando…</p>
      )}
      <ol className="steps">
        <li>Abra a extensão GamersClub Booster no navegador.</li>
        <li>Vá na aba “Discord”.</li>
        <li>Cole a URL no campo do webhook e, em “Nome do servidor”, escreva Zenha.</li>
        <li>Clique em “Testar”: o cartão aparece no chat da sala em que você estiver.</li>
      </ol>
    </>
  );
}
