import { Bookmark, Download, ExternalLink, Paperclip, Send, Trash2 } from "lucide-react";
import { type KeyboardEvent, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Item, Session, Transfer } from "./session.ts";
import { formatSize, segments, summary, type WebhookPost } from "./text.ts";
import { Avatar, CopyButton } from "./ui.tsx";

const MAX_TEXT = 2000;
const NEAR_BOTTOM_PX = 80;
const clock = new Intl.DateTimeFormat("pt-BR", { hour: "2-digit", minute: "2-digit" });
const day = new Intl.DateTimeFormat("pt-BR", { day: "numeric", month: "long" });

export function Chat({ session }: { session: Session }) {
  const feed = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const height = useRef(0);
  const { items } = session;
  const first = items[0]?.id;
  const last = items.at(-1)?.id;

  useLayoutEffect(() => {
    const element = feed.current;
    if (!element) return;
    if (pinned.current) element.scrollTop = element.scrollHeight;
    else element.scrollTop += element.scrollHeight - height.current;
  }, [first]);

  useLayoutEffect(() => {
    const element = feed.current;
    if (element && pinned.current) element.scrollTop = element.scrollHeight;
  }, [last]);

  useEffect(() => {
    const element = feed.current;
    if (!element) return;
    const observer = new ResizeObserver(() => {
      if (pinned.current) element.scrollTop = element.scrollHeight;
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const people = session.room;
  let previousDay = "";
  return (
    <section
      className="chat"
      aria-label="Chat da sala"
      onDragOver={(event) => event.preventDefault()}
      onDrop={(event) => {
        event.preventDefault();
        for (const file of event.dataTransfer.files) void session.sendFile(file);
      }}
    >
      <div
        className="feed"
        ref={feed}
        role="log"
        aria-label="Mensagens"
        tabIndex={0}
        onScroll={({ currentTarget: element }) => {
          height.current = element.scrollHeight;
          pinned.current =
            element.scrollHeight - element.scrollTop - element.clientHeight < NEAR_BOTTOM_PX;
        }}
      >
        {session.hasMore && (
          <button
            type="button"
            className="older"
            onClick={() => {
              pinned.current = false;
              height.current = feed.current?.scrollHeight ?? 0;
              void session.loadHistory(session.oldestSaved());
            }}
          >
            Carregar mensagens antigas
          </button>
        )}
        {items.length === 0 && session.status === "connected" && (
          <p className="empty">Nenhuma mensagem ainda.</p>
        )}
        {items.map((item) => {
          const date = day.format(item.at);
          const divider = date !== previousDay;
          previousDay = date;
          const person = people?.getParticipantByIdentity(item.sender);
          return (
            <div key={item.id}>
              {divider && <p className="date">{date}</p>}
              <article>
                <Avatar
                  name={item.name}
                  id={item.sender}
                  src={person && session.avatarOf(person)}
                />
                <div className="body">
                  <p className="author">
                    <strong>{item.name}</strong>
                    <time dateTime={new Date(item.at).toISOString()}>{clock.format(item.at)}</time>
                    {item.kind === "text" && item.saved && (
                      <Bookmark role="img" aria-label="Mensagem salva" />
                    )}
                    {item.kind === "text" && item.sender === session.account.userId && (
                      <button
                        type="button"
                        className="icon remove"
                        aria-label="Apagar mensagem"
                        title="Apagar mensagem"
                        onClick={() => void session.deleteMessage(item)}
                      >
                        <Trash2 />
                      </button>
                    )}
                  </p>
                  <Body item={item} />
                </div>
              </article>
            </div>
          );
        })}
      </div>
      <Composer session={session} onSend={() => (pinned.current = true)} />
    </section>
  );
}

function Body({ item }: { item: Item }) {
  if (item.kind === "file") return <FileCard transfer={item.transfer} />;
  if (item.kind === "webhook") return <WebhookCard post={item.post} />;
  return (
    <p className="text">
      <RichText text={item.text} />
    </p>
  );
}

function RichText({ text }: { text: string }) {
  return segments(text).map((segment, index) =>
    segment.url ? (
      <a key={index} href={segment.url} target="_blank" rel="noopener noreferrer">
        {segment.text}
      </a>
    ) : (
      segment.text
    ),
  );
}

function FileCard({ transfer }: { transfer: Transfer }) {
  const { name, url, image, progress, failed, size } = transfer;
  if (image && url && !failed) {
    return (
      <a className="picture" href={url} target="_blank" rel="noopener noreferrer">
        <img src={url} alt={name} />
      </a>
    );
  }
  return (
    <div className="card">
      <div>
        <strong>{name}</strong>
        <span>
          {failed
            ? "A transferência falhou"
            : progress < 1
              ? `${Math.floor(progress * 100)}% de ${formatSize(size)}`
              : formatSize(size)}
        </span>
      </div>
      {url && !failed && (
        <a className="button" href={url} download={name}>
          <Download /> Baixar
        </a>
      )}
    </div>
  );
}

function WebhookCard({ post }: { post: WebhookPost }) {
  const card = summary(post);
  if (card?.kind === "lobby") {
    return (
      <div className="card">
        <div>
          <strong>{card.nick ? `${card.nick} abriu uma lobby` : "Lobby aberta"}</strong>
          <span>Gamers Club</span>
        </div>
        <a className="button primary" href={card.url} target="_blank" rel="noopener noreferrer">
          Entrar na lobby <ExternalLink />
        </a>
      </div>
    );
  }
  if (card?.kind === "match") {
    return (
      <div className="card">
        <div>
          <strong>{card.teams.join(" × ")}</strong>
          <span>{card.map ?? "Partida pronta"}</span>
        </div>
        <CopyButton text={card.connect.command} label="Copiar connect" />
        <a className="button primary" href={card.connect.url}>
          Entrar no servidor
        </a>
      </div>
    );
  }
  return (
    <div className="text">
      {post.content && (
        <p>
          <RichText text={post.content} />
        </p>
      )}
      {post.embeds?.map((embed, index) => (
        <div className="card column" key={index}>
          {embed.title && (
            <strong>
              <RichText
                text={
                  embed.url?.startsWith("https://")
                    ? `[${embed.title.replace(/[[\]\n]/g, " ")}](${embed.url})`
                    : embed.title
                }
              />
            </strong>
          )}
          {embed.description && (
            <p>
              <RichText text={embed.description} />
            </p>
          )}
          {embed.fields?.map((field, position) => (
            <p key={position}>
              <b>{field.name}</b> <RichText text={field.value} />
            </p>
          ))}
        </div>
      ))}
    </div>
  );
}

function Composer({ session, onSend }: { session: Session; onSend: () => void }) {
  const [text, setText] = useState("");
  const [save, setSave] = useState(false);
  const [busy, setBusy] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);
  const connected = session.status === "connected";
  const tooLong = [...text].length > MAX_TEXT;

  const send = async () => {
    const message = text.trim();
    if (!message || tooLong || busy || !connected) return;
    setBusy(true);
    onSend();
    if (await session.sendText(message, save)) setText("");
    setBusy(false);
    field.current?.focus();
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
    event.preventDefault();
    void send();
  };

  return (
    <form
      className="composer"
      onSubmit={(event) => {
        event.preventDefault();
        void send();
      }}
    >
      <label className="icon" title="Enviar arquivo">
        <Paperclip aria-hidden="true" />
        <input
          type="file"
          multiple
          aria-label="Enviar arquivo"
          disabled={!connected}
          onChange={(event) => {
            for (const file of event.target.files ?? []) void session.sendFile(file);
            event.target.value = "";
            onSend();
          }}
        />
      </label>
      <button
        type="button"
        className={`icon${save ? " active" : ""}`}
        aria-pressed={save}
        aria-label="Salvar mensagem na sala"
        title={save ? "Mensagem será salva" : "Mensagem temporária (clique para salvar)"}
        onClick={() => setSave(!save)}
      >
        <Bookmark />
      </button>
      <textarea
        ref={field}
        rows={1}
        value={text}
        aria-label="Mensagem"
        aria-invalid={tooLong}
        placeholder={save ? "Mensagem salva" : "Mensagem temporária"}
        enterKeyHint="send"
        onChange={(event) => setText(event.target.value)}
        onKeyDown={onKeyDown}
        onPaste={(event) => {
          const files = [...event.clipboardData.files];
          if (!files.length) return;
          event.preventDefault();
          for (const file of files) void session.sendFile(file);
        }}
      />
      {tooLong && <small className="error">Máximo de 2.000 letras</small>}
      <button
        type="submit"
        className="icon send"
        aria-label="Enviar mensagem"
        disabled={!text.trim() || tooLong || busy || !connected}
      >
        <Send />
      </button>
    </form>
  );
}
