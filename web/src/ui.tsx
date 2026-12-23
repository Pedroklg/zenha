import { Check, Copy, X } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";

const AVATAR_COLORS = ["#5cc8ff", "#3dd68c", "#ffb454", "#ff8fa3", "#b69cff", "#6fe0d0"];

export function Avatar({ name, id, src }: { name: string; id: string; src?: string }) {
  if (src) return <img className="avatar" src={src} alt="" />;
  const hash = [...id].reduce((sum, letter) => sum + (letter.codePointAt(0) ?? 0), 0);
  return (
    <span
      className="avatar"
      style={{ background: AVATAR_COLORS[hash % AVATAR_COLORS.length] }}
      aria-hidden="true"
    >
      {[...name.trim()][0]?.toUpperCase() ?? "?"}
    </span>
  );
}

export function Dialog({
  title,
  onClose,
  children,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);
  return (
    <dialog
      ref={dialog}
      aria-labelledby={id}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
    >
      <header>
        <h2 id={id}>{title}</h2>
        <button type="button" className="icon" aria-label="Fechar" onClick={onClose}>
          <X />
        </button>
      </header>
      {children}
    </dialog>
  );
}

export function CopyButton({
  text,
  label,
  disabled,
}: {
  text: string;
  label: string;
  disabled?: boolean;
}) {
  const [result, setResult] = useState<"copied" | "failed">();
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text);
          setResult("copied");
        } catch {
          setResult("failed");
        }
        setTimeout(() => setResult(undefined), 2000);
      }}
    >
      {result === "copied" ? <Check /> : <Copy />}
      <span aria-live="polite">
        {result === "copied" ? "Copiado" : result === "failed" ? "Não deu para copiar" : label}
      </span>
    </button>
  );
}

export function RecoveryCode({ code, onClose }: { code: string; onClose: () => void }) {
  return (
    <Dialog title="Guarde seu código" onClose={onClose}>
      <p>
        Ele recupera sua conta se você perder todos os aparelhos. O Zenha não mostra este código de
        novo aqui.
      </p>
      <code className="secret">{code}</code>
      <div className="actions">
        <CopyButton text={code} label="Copiar código" />
        <button type="button" className="primary" onClick={onClose}>
          Já guardei
        </button>
      </div>
    </Dialog>
  );
}
