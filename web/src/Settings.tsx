import { type FormEvent, useEffect, useState } from "react";
import { type Device, devices as fetchDevices } from "./api.ts";
import type { Session } from "./session.ts";
import { useStore } from "./store.ts";
import { Dialog } from "./ui.tsx";

const lastUsed = new Intl.DateTimeFormat("pt-BR", { dateStyle: "medium" });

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
  const [microphones, setMicrophones] = useState<MediaDeviceInfo[]>([]);
  const [devices, setDevices] = useState<Device[]>();
  const [confirming, setConfirming] = useState<string>();
  const [error, setError] = useState<string>();
  const { preferences } = session;

  const load = async (unlink?: string) => {
    setError(undefined);
    try {
      const response = await fetchDevices(session.account, unlink);
      setDevices(response.devices);
      setConfirming(undefined);
      if (response.new_code) onRecoveryCode(response.new_code);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Não deu para listar os aparelhos.");
    }
  };

  useEffect(() => {
    void load();
    const refresh = async () => {
      const all = (await navigator.mediaDevices?.enumerateDevices()) ?? [];
      setMicrophones(all.filter((device) => device.kind === "audioinput" && device.label));
    };
    void refresh();
    navigator.mediaDevices?.addEventListener("devicechange", refresh);
    return () => navigator.mediaDevices?.removeEventListener("devicechange", refresh);
  }, []);

  const rename = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const name = String(new FormData(event.currentTarget).get("name")).trim();
    if (name) void session.rename(name);
  };

  return (
    <Dialog title="Configurações" onClose={onClose}>
      <h3>Áudio</h3>
      <label>
        Microfone
        <select
          value={preferences.microphone ?? ""}
          onChange={(event) =>
            void session.applyMicrophone({ microphone: event.target.value || undefined })
          }
        >
          <option value="">Padrão do sistema</option>
          {microphones
            .filter(({ deviceId }) => deviceId !== "default" && deviceId !== "communications")
            .map(({ deviceId, label }) => (
              <option key={deviceId} value={deviceId}>
                {label}
              </option>
            ))}
        </select>
        {microphones.length === 0 && (
          <small>Entre em uma sala e permita o microfone para ver a lista.</small>
        )}
      </label>
      <label className="switch">
        Supressão de ruído
        <input
          type="checkbox"
          role="switch"
          checked={preferences.noiseSuppression}
          onChange={(event) =>
            void session.applyMicrophone({ noiseSuppression: event.target.checked })
          }
        />
      </label>
      <label className="switch">
        Cancelar eco
        <input
          type="checkbox"
          role="switch"
          checked={preferences.echoCancellation}
          onChange={(event) =>
            void session.applyMicrophone({ echoCancellation: event.target.checked })
          }
        />
      </label>

      <h3>Conta</h3>
      <form className="inline" onSubmit={rename}>
        <label>
          Seu nome
          <input name="name" required maxLength={32} defaultValue={session.account.name} />
        </label>
        <button type="submit">Salvar</button>
      </form>

      <h3>Aparelhos</h3>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      {!devices && !error && <p>Carregando…</p>}
      <ul className="devices">
        {devices?.map((device) => (
          <li key={device.id}>
            <div>
              <strong>{device.current ? "Este navegador" : device.last_name || "Aparelho"}</strong>
              <span>
                {device.current ? "Em uso agora" : `Usado em ${lastUsed.format(device.last_used_unix_ms)}`}
              </span>
            </div>
            {!device.current && (
              <button
                type="button"
                className={confirming === device.id ? "danger" : undefined}
                onClick={() =>
                  confirming === device.id ? void load(device.id) : setConfirming(device.id)
                }
              >
                {confirming === device.id ? "Confirmar" : "Desvincular"}
              </button>
            )}
          </li>
        ))}
      </ul>
      {confirming && confirming !== "self" && <p>Desvincular também troca seu código de recuperação.</p>}
      {confirming === "self" && (
        <p>Para voltar, você vai precisar de um link do PC ou do código de recuperação.</p>
      )}
      <button
        type="button"
        className={confirming === "self" ? "danger" : undefined}
        onClick={() => (confirming === "self" ? onForget() : setConfirming("self"))}
      >
        {confirming === "self" ? "Confirmar saída" : "Sair da conta neste navegador"}
      </button>
    </Dialog>
  );
}
