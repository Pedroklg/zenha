import {
  type AudioCaptureOptions,
  DisconnectReason,
  type Participant,
  type RemoteParticipant,
  type RemoteTrackPublication,
  Room,
  RoomEvent,
  Track,
  VideoPresets,
} from "livekit-client";
import * as api from "./api.ts";
import {
  loadRoomKeys,
  type Preferences,
  Store,
  saveAccount,
  savePreferences,
  saveRoomKeys,
} from "./store.ts";
import { safeMime, type WebhookPost } from "./text.ts";

const MAX_FILE_BYTES = 50 * 1024 * 1024;
const MAX_TEXT = 2000;
const MAX_REJOINS = 6;
const AVATAR = "zenha.avatar";
const DEAFENED = "zenha.deafened";

export type Transfer = {
  id: string;
  name: string;
  size: number;
  progress: number;
  url?: string;
  image: boolean;
  failed?: boolean;
};

export type Item = {
  id: string;
  sender: string;
  name: string;
  at: number;
} & (
  | { kind: "text"; text: string; saved: boolean }
  | { kind: "file"; transfer: Transfer }
  | { kind: "webhook"; post: WebhookPost }
);

export type Status = "lobby" | "connecting" | "connected" | "reconnecting" | "elsewhere";

const encode = (value: unknown) => new TextEncoder().encode(JSON.stringify(value));

export class Session extends Store {
  rooms: api.RoomSummary[] = [];
  roomsLoaded = false;
  status: Status = "lobby";
  room?: Room;
  roomName?: string;
  items: Item[] = [];
  hasMore = false;
  muted = false;
  deafened = false;
  listenOnly = false;
  audioBlocked = false;
  watching?: string;
  notice?: string;
  rejected?: "invite" | "device";
  avatars = new Map<string, string>();

  #token = "";
  #attempt = 0;
  #loadingHistory?: number;
  #requestedAvatars = new Set<string>();

  constructor(
    public account: api.Account,
    public preferences: Preferences,
  ) {
    super();
  }

  setNotice(notice?: string) {
    this.notice = notice;
    this.changed();
  }

  #fail(error: unknown) {
    if (error instanceof api.ApiError) {
      if (error.code === "invalid invite code") this.rejected = "invite";
      if (["invalid device secret", "account_required"].includes(error.code)) {
        this.rejected = "device";
      }
    }
    this.setNotice(error instanceof Error ? error.message : "Algo deu errado. Tente de novo.");
  }

  async refreshRooms() {
    const { invite } = this.account;
    try {
      this.rooms = await api.listRooms(this.account, loadRoomKeys());
      this.roomsLoaded = true;
      this.changed();
    } catch (error) {
      if (invite !== this.account.invite) return;
      if (!this.roomsLoaded || (error instanceof api.ApiError && error.status === 401)) {
        this.#fail(error);
      }
    }
  }

  title(name = this.roomName) {
    return this.rooms.find((room) => room.name === name)?.title || name || "";
  }

  setInvite(invite: string) {
    this.account = { ...this.account, invite };
    this.rejected = undefined;
    saveAccount(this.account);
    this.changed();
    void this.refreshRooms();
  }

  async unlock(room: string, password: string) {
    const { room: owner, room_key } = await api.unlockRoom(this.account, room, password);
    saveRoomKeys({ ...loadRoomKeys(), [owner]: room_key });
    await this.refreshRooms();
  }

  async join(name: string) {
    const attempt = ++this.#attempt;
    await this.#close();
    if (attempt !== this.#attempt) return;
    this.roomName = name;
    this.status = "connecting";
    this.items = [];
    this.hasMore = false;
    this.setNotice(undefined);
    try {
      await this.#connect(name, attempt);
    } catch (error) {
      if (attempt !== this.#attempt) return;
      await this.leave();
      this.#fail(
        error instanceof api.ApiError ? error : new Error("Não deu para entrar na sala. Tente de novo."),
      );
    }
  }

  async leave() {
    this.#attempt += 1;
    this.status = "lobby";
    this.roomName = undefined;
    this.changed();
    await this.#close();
    void this.refreshRooms();
  }

  async #close() {
    const room = this.room;
    this.room = undefined;
    this.watching = undefined;
    for (const item of this.items) {
      if (item.kind === "file" && item.transfer.url) URL.revokeObjectURL(item.transfer.url);
    }
    this.items = [];
    this.changed();
    await room?.disconnect();
  }

  async #fetchToken(name: string) {
    const parent = this.rooms.find((room) => room.name === name)?.parent;
    const keys = loadRoomKeys();
    const response = await api.fetchToken(this.account, name, keys[name] ?? (parent && keys[parent]));
    this.#token = response.token;
    return response;
  }

  async #connect(name: string, attempt: number) {
    const { token, livekit_url } = await this.#fetchToken(name);
    if (attempt !== this.#attempt) return;
    const room = new Room({
      adaptiveStream: false,
      audioCaptureDefaults: this.#captureOptions(),
    });
    this.#bind(room);
    await room.connect(livekit_url, token, { autoSubscribe: false });
    if (attempt !== this.#attempt) return void room.disconnect();
    this.room = room;
    this.status = "connected";
    for (const participant of room.remoteParticipants.values()) this.#onParticipant(participant);
    this.changed();
    void this.#publishState(room);
    void this.#loadAvatar(room.localParticipant);
    void this.loadHistory();
    void this.refreshRooms();
    await this.#openMicrophone(room);
  }

  #captureOptions(): AudioCaptureOptions {
    const { microphone, noiseSuppression, echoCancellation } = this.preferences;
    return { deviceId: microphone, noiseSuppression, echoCancellation, autoGainControl: true };
  }

  async #openMicrophone(room: Room) {
    try {
      await room.localParticipant.setMicrophoneEnabled(!this.muted, this.#captureOptions());
      this.listenOnly = false;
    } catch {
      this.listenOnly = true;
      this.notice = "Sem acesso ao microfone: você só está ouvindo. Libere nas permissões do navegador.";
    }
    this.changed();
  }

  async #publishState(room: Room) {
    try {
      await room.localParticipant.setAttributes({ [DEAFENED]: this.deafened ? "1" : "0" });
    } catch (error) {
      console.warn("could not publish the headphone state", error);
    }
  }

  #bind(room: Room) {
    const current =
      <A extends unknown[]>(handler: (...args: A) => void) =>
      (...args: A) => {
        if (this.room !== room) return;
        handler(...args);
        this.changed();
      };
    const redraw = current(() => {});
    const reconnecting = current(() => {
      this.status = "reconnecting";
    });
    room.registerByteStreamHandler("file", (reader, sender) => {
      if (this.room === room) void this.#receiveFile(reader, sender.identity);
    });
    room
      .on(RoomEvent.ParticipantConnected, current((p: RemoteParticipant) => this.#onParticipant(p)))
      .on(
        RoomEvent.ParticipantDisconnected,
        current((p: RemoteParticipant) => {
          if (this.watching === p.identity) this.watching = undefined;
        }),
      )
      .on(
        RoomEvent.TrackPublished,
        current((publication: RemoteTrackPublication, p: RemoteParticipant) =>
          this.#onPublication(publication, p),
        ),
      )
      .on(
        RoomEvent.TrackUnpublished,
        current((publication: RemoteTrackPublication, p: RemoteParticipant) => {
          if (publication.source === Track.Source.ScreenShare && this.watching === p.identity) {
            this.watching = undefined;
          }
        }),
      )
      .on(
        RoomEvent.TrackSubscribed,
        current((track, publication, p) => {
          if (track.kind !== Track.Kind.Audio) return;
          track.attach();
          publication.setEnabled(!this.deafened);
          this.#applyVolume(p);
        }),
      )
      .on(RoomEvent.TrackUnsubscribed, (track) => void track.detach())
      .on(
        RoomEvent.ParticipantAttributesChanged,
        current((_changed, p) => void this.#loadAvatar(p)),
      )
      .on(RoomEvent.TrackMuted, redraw)
      .on(RoomEvent.TrackUnmuted, redraw)
      .on(RoomEvent.LocalTrackPublished, redraw)
      .on(RoomEvent.LocalTrackUnpublished, redraw)
      .on(RoomEvent.ActiveSpeakersChanged, redraw)
      .on(RoomEvent.ParticipantNameChanged, redraw)
      .on(
        RoomEvent.AudioPlaybackStatusChanged,
        current(() => {
          this.audioBlocked = !room.canPlaybackAudio;
        }),
      )
      .on(RoomEvent.SignalReconnecting, reconnecting)
      .on(RoomEvent.Reconnecting, reconnecting)
      .on(
        RoomEvent.Reconnected,
        current(() => {
          this.status = "connected";
        }),
      )
      .on(
        RoomEvent.DataReceived,
        current((payload, sender, _kind, topic) => this.#onData(payload, sender, topic)),
      )
      .on(
        RoomEvent.Disconnected,
        current((reason) => void this.#onDisconnected(reason)),
      );
  }

  async #onDisconnected(reason?: DisconnectReason) {
    const name = this.roomName;
    if (reason === DisconnectReason.DUPLICATE_IDENTITY) {
      this.#attempt += 1;
      await this.#close();
      this.status = "elsewhere";
      this.changed();
      return;
    }
    if (
      reason === DisconnectReason.PARTICIPANT_REMOVED ||
      reason === DisconnectReason.ROOM_DELETED ||
      !name
    ) {
      await this.leave();
      this.setNotice(
        reason === DisconnectReason.ROOM_DELETED ? "A sala foi apagada" : "Você foi removido da sala",
      );
      return;
    }
    const attempt = ++this.#attempt;
    this.room = undefined;
    this.watching = undefined;
    this.status = "reconnecting";
    this.changed();
    for (let retry = 0; retry < MAX_REJOINS; retry += 1) {
      await new Promise((resolve) => setTimeout(resolve, Math.min(1000 * 2 ** retry, 15_000)));
      if (attempt !== this.#attempt) return;
      try {
        await this.#connect(name, attempt);
        return;
      } catch (error) {
        if (error instanceof api.ApiError && error.status >= 400 && error.status < 429) break;
      }
    }
    if (attempt !== this.#attempt) return;
    await this.leave();
    this.setNotice("A conexão caiu e não voltou. Entre de novo na sala.");
  }

  #onParticipant(participant: RemoteParticipant) {
    void this.#loadAvatar(participant);
    for (const publication of participant.trackPublications.values()) {
      this.#onPublication(publication as RemoteTrackPublication, participant);
    }
  }

  #onPublication(publication: RemoteTrackPublication, participant: RemoteParticipant) {
    const share =
      publication.source === Track.Source.ScreenShare ||
      publication.source === Track.Source.ScreenShareAudio;
    publication.setSubscribed(share ? this.watching === participant.identity : true);
  }

  watch(identity?: string) {
    this.watching = identity;
    for (const participant of this.room?.remoteParticipants.values() ?? []) {
      for (const publication of participant.trackPublications.values()) {
        this.#onPublication(publication as RemoteTrackPublication, participant);
      }
    }
    this.changed();
  }

  volume(identity: string) {
    return this.preferences.volumes[identity] ?? 100;
  }

  setVolume(identity: string, percent: number) {
    this.updatePreferences({ volumes: { ...this.preferences.volumes, [identity]: percent } });
    const participant = this.room?.remoteParticipants.get(identity.replace("share:", ""));
    if (participant) this.#applyVolume(participant);
  }

  #applyVolume(participant: RemoteParticipant) {
    const volume = this.volume(participant.identity) / 100;
    participant.setVolume(volume, Track.Source.Microphone);
    participant.setVolume(
      this.volume(`share:${participant.identity}`) / 100,
      Track.Source.ScreenShareAudio,
    );
  }

  updatePreferences(change: Partial<Preferences>) {
    this.preferences = { ...this.preferences, ...change };
    savePreferences(this.preferences);
    this.changed();
  }

  async applyMicrophone(change: Partial<Preferences>) {
    this.updatePreferences(change);
    const track = this.room?.localParticipant.getTrackPublication(Track.Source.Microphone)?.audioTrack;
    try {
      await track?.restartTrack(this.#captureOptions());
    } catch {
      this.setNotice("Não deu para usar esse microfone. Escolha outro.");
    }
  }

  async toggleMuted() {
    this.muted = this.listenOnly ? false : !this.muted;
    this.changed();
    if (this.room) await this.#openMicrophone(this.room);
  }

  toggleDeafened() {
    this.deafened = !this.deafened;
    for (const participant of this.room?.remoteParticipants.values() ?? []) {
      for (const publication of participant.audioTrackPublications.values()) {
        (publication as RemoteTrackPublication).setEnabled(!this.deafened);
      }
    }
    if (this.room) void this.#publishState(this.room);
    this.changed();
  }

  get sharing() {
    return this.room?.localParticipant.isScreenShareEnabled ?? false;
  }

  async toggleShare() {
    const local = this.room?.localParticipant;
    if (!local) return;
    try {
      await local.setScreenShareEnabled(
        !this.sharing,
        {
          audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false },
          contentHint: "motion",
          resolution: { ...VideoPresets.h1080.resolution, frameRate: 60 },
          systemAudio: "include",
          surfaceSwitching: "include",
        },
        {
          videoCodec: "h264",
          simulcast: false,
          screenShareEncoding: { maxBitrate: 8_000_000, maxFramerate: 60 },
          dtx: false,
          red: false,
        },
      );
    } catch (error) {
      if (!(error instanceof DOMException && error.name === "NotAllowedError")) {
        this.setNotice("Não deu para transmitir a tela.");
      }
    }
    this.changed();
  }

  async startAudio() {
    await this.room?.startAudio();
    this.audioBlocked = !(this.room?.canPlaybackAudio ?? true);
    this.changed();
  }

  async rename(name: string) {
    this.account = { ...this.account, name };
    saveAccount(this.account);
    this.changed();
    await this.room?.localParticipant.setName(name);
  }

  async #loadAvatar(participant: Participant) {
    const version = participant.attributes[AVATAR];
    if (!version || !/^[\w-]{1,32}$/.test(version)) return;
    const key = `${participant.identity}:${version}`;
    if (this.#requestedAvatars.has(key)) return;
    this.#requestedAvatars.add(key);
    try {
      const blob = await api.avatar(this.#token, participant.identity, version);
      this.avatars.set(key, URL.createObjectURL(blob));
      this.changed();
    } catch {
      this.#requestedAvatars.delete(key);
    }
  }

  avatarOf(participant: Participant) {
    return this.avatars.get(`${participant.identity}:${participant.attributes[AVATAR]}`);
  }

  isDeafened(participant: Participant) {
    return participant === this.room?.localParticipant
      ? this.deafened
      : participant.attributes[DEAFENED] === "1";
  }

  #nameOf(identity: string) {
    if (identity === this.account.userId) return this.account.name;
    return this.room?.getParticipantByIdentity(identity)?.name || "Alguém";
  }

  #add(items: Item[]) {
    const known = new Set(this.items.map((item) => item.id));
    const fresh = items.filter((item) => !known.has(item.id));
    this.items = [...this.items, ...fresh].sort((a, b) => a.at - b.at);
    this.changed();
  }

  #remove(id: string) {
    this.items = this.items.filter((item) => item.id !== id);
    this.changed();
  }

  #onData(payload: Uint8Array, sender: Participant | undefined, topic?: string) {
    let data: Record<string, unknown>;
    try {
      data = JSON.parse(new TextDecoder().decode(payload));
    } catch {
      return;
    }
    if (sender) {
      if (topic === "chat") this.#onChat(data, sender);
      if (topic === "chat.delete") {
        const item = this.items.find((entry) => entry.id === data.id);
        if (item?.sender === sender.identity) this.#remove(item.id);
      }
      return;
    }
    switch (topic) {
      case "webhook": {
        const post = data as unknown as WebhookPost;
        if (typeof post.id === "string") this.#add([webhookItem(post)]);
        break;
      }
      case "rooms.changed":
        void this.refreshRooms();
        break;
      case "admin.chat_delete":
        this.#remove(String(data.id));
        break;
      case "admin.stop_share":
        if (this.sharing) {
          void this.toggleShare();
          this.notice = "Um admin parou sua transmissão";
        }
        break;
      case "admin.move":
        void this.#onMoved(data);
        break;
    }
  }

  async #onMoved(data: Record<string, unknown>) {
    const unlock = data.unlock as { room: string; room_key: string } | undefined;
    if (unlock) saveRoomKeys({ ...loadRoomKeys(), [unlock.room]: unlock.room_key });
    const target = String(data.to_room);
    await this.join(target);
    if (this.roomName === target) this.setNotice(`Um admin moveu você para ${this.title(target)}`);
  }

  #onChat(data: Record<string, unknown>, sender: Participant) {
    const { id, text, sent_at_unix_ms, saved } = data;
    if (typeof id !== "string" || id.length > 64 || typeof text !== "string") return;
    if (!text.trim() || [...text].length > MAX_TEXT) return;
    this.#add([
      {
        kind: "text",
        id,
        text,
        sender: sender.identity,
        name: sender.name || "Alguém",
        at: typeof sent_at_unix_ms === "number" ? sent_at_unix_ms : Date.now(),
        saved: saved === true,
      },
    ]);
  }

  async #withToken<T>(call: (token: string) => Promise<T>): Promise<T> {
    try {
      return await call(this.#token);
    } catch (error) {
      if (!(error instanceof api.ApiError && error.status === 401 && this.roomName)) throw error;
      await this.#fetchToken(this.roomName);
      return call(this.#token);
    }
  }

  async loadHistory(before?: string) {
    const name = this.roomName;
    const attempt = this.#attempt;
    if (!name || this.#loadingHistory === attempt) return;
    this.#loadingHistory = attempt;
    try {
      const page = await this.#withToken((token) => api.chatHistory(token, name, before));
      if (attempt !== this.#attempt) return;
      this.hasMore = page.has_more;
      this.#add([
        ...page.messages.map(
          ({ message, sender_id }): Item => ({
            kind: "text",
            id: message.id,
            text: message.text,
            sender: sender_id,
            name: message.sender,
            at: message.sent_at_unix_ms,
            saved: true,
          }),
        ),
        ...(page.webhook_posts ?? []).map(webhookItem),
      ]);
    } catch {
      if (attempt === this.#attempt) this.setNotice("Não deu para carregar as mensagens salvas.");
    } finally {
      if (this.#loadingHistory === attempt) this.#loadingHistory = undefined;
    }
  }

  oldestSaved() {
    return this.items.find((item) => item.kind === "text" && item.saved)?.id;
  }

  async sendText(text: string, save: boolean): Promise<boolean> {
    const room = this.room;
    const name = this.roomName;
    if (!room || !name) return false;
    let message: api.ChatMessage = {
      id: crypto.randomUUID(),
      sender: this.account.userId,
      sent_at_unix_ms: Date.now(),
      text,
    };
    try {
      if (save) {
        const saved = await this.#withToken((token) => api.saveChat(token, name, message));
        message = { ...saved, sender: this.account.userId };
      }
      await room.localParticipant.publishData(encode(message), { reliable: true, topic: "chat" });
    } catch {
      this.setNotice("A mensagem não foi enviada. Tente de novo.");
      return false;
    }
    this.#add([
      {
        kind: "text",
        id: message.id,
        text: message.text,
        sender: this.account.userId,
        name: this.account.name,
        at: message.sent_at_unix_ms,
        saved: save,
      },
    ]);
    return true;
  }

  async deleteMessage(item: Item) {
    const name = this.roomName;
    if (!name || !this.room || item.kind !== "text") return;
    try {
      if (item.saved) await this.#withToken((token) => api.deleteChat(token, name, item.id));
      await this.room.localParticipant.publishData(encode({ id: item.id }), {
        reliable: true,
        topic: "chat.delete",
      });
      this.#remove(item.id);
    } catch {
      this.setNotice("Não deu para apagar a mensagem.");
    }
  }

  #fileItem(transfer: Transfer, sender: string): Item {
    return {
      kind: "file",
      id: transfer.id,
      sender,
      name: this.#nameOf(sender),
      at: Date.now(),
      transfer,
    };
  }

  #updateTransfer(id: string, change: Partial<Transfer>) {
    this.items = this.items.map((item) =>
      item.id === id && item.kind === "file"
        ? { ...item, transfer: { ...item.transfer, ...change } }
        : item,
    );
    this.changed();
  }

  async sendFile(file: File) {
    const room = this.room;
    if (!room) return;
    if (file.size === 0 || file.size > MAX_FILE_BYTES) {
      this.setNotice("Envie arquivos de até 50 MB.");
      return;
    }
    const id = crypto.randomUUID();
    const mime = safeMime(file.name);
    this.#add([
      this.#fileItem(
        {
          id,
          name: file.name,
          size: file.size,
          progress: 0,
          url: URL.createObjectURL(new Blob([file], { type: mime })),
          image: mime.startsWith("image/"),
        },
        this.account.userId,
      ),
    ]);
    try {
      await room.localParticipant.sendFile(file, {
        topic: "file",
        mimeType: mime,
        compress: false,
        onProgress: (progress) => this.#updateTransfer(id, { progress }),
      });
      this.#updateTransfer(id, { progress: 1 });
    } catch {
      this.#updateTransfer(id, { failed: true });
    }
  }

  async #receiveFile(
    reader: { info: { id: string; name: string; size?: number } } & AsyncIterable<Uint8Array>,
    sender: string,
  ) {
    const { size, id, name } = reader.info;
    if (!size || size > MAX_FILE_BYTES) return;
    const mime = safeMime(name);
    const transfer = {
      id,
      name: name.slice(0, 120),
      size,
      progress: 0,
      image: mime.startsWith("image/"),
    };
    this.#add([this.#fileItem(transfer, sender)]);
    const chunks: Uint8Array<ArrayBuffer>[] = [];
    let received = 0;
    let drawn = 0;
    try {
      for await (const chunk of reader) {
        received += chunk.length;
        if (received > size) throw new Error("file is larger than announced");
        chunks.push(new Uint8Array(chunk));
        if (Date.now() - drawn > 200) {
          drawn = Date.now();
          this.#updateTransfer(id, { progress: received / size });
        }
      }
      if (received !== size) throw new Error("file is incomplete");
      const url = URL.createObjectURL(new Blob(chunks, { type: mime }));
      if (this.items.some((item) => item.id === id)) {
        this.#updateTransfer(id, { progress: 1, url });
      } else {
        URL.revokeObjectURL(url);
      }
    } catch (error) {
      console.warn("receiving a file failed", error);
      this.#updateTransfer(id, { failed: true });
    }
  }
}

function webhookItem(post: WebhookPost): Item {
  return {
    kind: "webhook",
    id: `webhook-${post.id}`,
    sender: `webhook-${post.name}`,
    name: post.name,
    at: post.sent_at_unix_ms,
    post,
  };
}
