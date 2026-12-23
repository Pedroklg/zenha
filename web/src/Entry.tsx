import { type FormEvent, useState } from "react";
import { type Account, ApiError, linkDevice, recover, register } from "./api.ts";
import { type Entry as EntryLink, parseEntry } from "./text.ts";

type Mode = "new" | "link" | "recover";

export function Entry({
  link,
  current,
  onCancel,
  onEnter,
}: {
  link: EntryLink;
  current?: string;
  onCancel: () => void;
  onEnter: (account: Account, recoveryCode?: string, rooms?: string) => void;
}) {
  const [mode, setMode] = useState<Mode>(link.link ? "link" : "new");
  const [error, setError] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [knownInvite, setKnownInvite] = useState(link.invite);

  const choose = (next: Mode) => {
    setMode(next);
    setError(undefined);
  };

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const field = (name: string) => String(form.get(name) ?? "").trim();
    const typed = parseEntry(field("invite"));
    const invite = knownInvite ?? typed.invite ?? field("invite");
    setBusy(true);
    setError(undefined);
    try {
      if (mode === "link") {
        const pasted = link.link ? link : parseEntry(field("link"));
        if (!pasted.link || !pasted.invite) {
          setError("Esse link não vincula uma conta. Copie o link inteiro no app do PC.");
          return;
        }
        const account = await linkDevice(pasted.invite, pasted.link);
        onEnter({
          userId: account.user_id,
          deviceSecret: account.device_secret,
          name: account.display_name || "Você",
          invite: pasted.invite,
        });
        return;
      }
      const name = field("name");
      const account =
        mode === "new"
          ? await register(invite, name)
          : await recover(invite, field("code"), name);
      onEnter(
        { userId: account.user_id, deviceSecret: account.device_secret, name, invite },
        account.recovery_code,
        typed.rooms,
      );
    } catch (failure) {
      if (failure instanceof ApiError && failure.code === "invalid invite code") {
        setKnownInvite(undefined);
      }
      setError(failure instanceof Error ? failure.message : "Algo deu errado. Tente de novo.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="entry">
      <form onSubmit={submit}>
        <p className="brand">
          <img src="/zenha.svg" alt="" width="40" height="40" /> Zenha
        </p>
        <h1>{link.link ? "Vincular este navegador" : "Entrar no Zenha"}</h1>
        {!link.link && (
          <div className="tabs" role="group" aria-label="Como entrar">
            <button type="button" aria-pressed={mode === "new"} onClick={() => choose("new")}>
              Sou novo aqui
            </button>
            <button type="button" aria-pressed={mode !== "new"} onClick={() => choose("link")}>
              Já uso no PC
            </button>
          </div>
        )}
        {link.link && (
          <p>
            {current
              ? `Este navegador está na conta de ${current}. Ao vincular, ele troca de conta.`
              : "Você vai usar aqui a mesma conta do app no PC."}
          </p>
        )}
        {mode === "link" && !link.link && (
          <>
            <ol>
              <li>No app do PC, abra Configurações e vá em Dispositivos.</li>
              <li>Clique em “Gerar link”.</li>
              <li>No celular, leia o QR code com a câmera. No computador, copie o link e cole aqui.</li>
            </ol>
            <label>
              Link de vínculo
              <input name="link" required autoComplete="off" spellCheck={false} />
            </label>
          </>
        )}
        {mode !== "link" && !knownInvite && (
          <label>
            Convite
            <input name="invite" required autoComplete="off" autoCapitalize="none" spellCheck={false} />
            <small>O link ou a senha que mandaram para você.</small>
          </label>
        )}
        {mode === "recover" && (
          <label>
            Código de recuperação
            <input name="code" required autoComplete="off" spellCheck={false} />
          </label>
        )}
        {mode !== "link" && (
          <label>
            Seu nome
            <input name="name" required maxLength={32} pattern=".*\S.*" autoComplete="nickname" />
          </label>
        )}
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? "Entrando…" : mode === "link" ? "Vincular" : "Entrar"}
        </button>
        {current && (
          <button type="button" onClick={onCancel}>
            Continuar como {current}
          </button>
        )}
        {!link.link && mode !== "new" && (
          <button
            type="button"
            className="quiet"
            onClick={() => choose(mode === "link" ? "recover" : "link")}
          >
            {mode === "link" ? "Usar o código de recuperação" : "Usar o link do PC"}
          </button>
        )}
      </form>
    </main>
  );
}
