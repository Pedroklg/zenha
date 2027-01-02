import {
  type AudioCaptureOptions,
  DisconnectReason,
  type LocalAudioTrack,
  type Participant,
  type RemoteParticipant,
  type RemoteTrackPublication,
  Room,
  RoomEvent,
  Track,
  VideoPresets,
} from "livekit-client";
import * as api from "./api.ts";
import { type Cue, playCue } from "./cues.ts";
import {
  loadAccount,
  loadRoomKeys,
  type Preferences,
  Store,
  saveAccount,
  savePreferences,
  saveRoomKeys,
} from "./store.ts";
import { MAX_TEXT, safeMime, validTime, type WebhookPost, withoutPerson } from "./text.ts";
import { Speakers, voiceLevel } from "./voice/speakers.ts";
import { Voice } from "./voice/voice.ts";
import type { Failure } from "./voice/voice.worker.ts";
import type { Reading } from "./voice/voice.worklet.ts";

const MAX_FILE_BYTES = 50 * 1024 * 1024;
const MAX_RECEIVES = 8;
const MAX_REJOINS = 6;
const TALK_RELEASE_MS = 200;
const SPEAKERS_POLL_MS = 100;
const AVATAR_PX = 512;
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

const onPhone = matchMedia("(pointer: coarse)").matches;

const encode = (value: unknown) => new TextEncoder().encode(JSON.stringify(value));

class Meter extends Store {
  reading?: Reading;

  show(reading?: Reading) {
    this.reading = reading;
    this.changed();
  }
}

export class Session extends Store {
  meter = new Meter();
  rooms: api.RoomSummary[] = [];
  roomsLoaded = false;
  status: Status = "lobby";
  room?: Room;
  roomName?: string;
  items: Item[] = [];
  hasMore = false;
  muted: boolean;
  deafened = false;
  talking = false;
  listenOnly = false;
  audioBlocked = false;
  watching?: string;
  notice?: string;
  rejected?: "invite" | "device";
  pendingRooms?: string;

  #token = "";
  #attempt = 0;
  #retryRooms = false;
  /** The next room list may still be from before the server saw this person leave. */
  #justLeft?: string;
  #loadingHistory?: number;
  #avatars = new Map<string, { version: string; url: string }>();
  #loadingAvatars = new Set<string>();
  #receiving = new Set<string>();
  #voice?: Voice;
  #microphoneWork: Promise<void> = Promise.resolve();
  #mutedBeforeDeafen = false;
  #release?: ReturnType<typeof setTimeout>;
  #speakers = new Speakers();

  constructor(
    public account: api.Account,
    public preferences: Preferences,
  ) {
    super();
    this.muted = preferences.mutedOnJoin;
  }

  #cue(cue: Cue) {
    if (this.preferences.sounds && !this.deafened) void playCue(cue, this.preferences.speaker);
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
    if (this.room && this.rejected === "invite") {
      this.setNotice("O convite mudou. Você continua na sala; ao sair, o Zenha pede o convite novo.");
      return;
    }
    this.setNotice(error instanceof Error ? error.message : "Algo deu errado. Tente de novo.");
  }

  async refreshRooms() {
    const { invite } = this.account;
    try {
      const rooms = await api.listRooms(this.account, loadRoomKeys());
      this.rooms = this.#justLeft ? withoutPerson(rooms, this.#justLeft, this.account.name) : rooms;
      this.#justLeft = undefined;
      this.roomsLoaded = true;
      this.#keepInvite(invite);
      this.changed();
      if (this.#retryRooms) void this.acceptRooms();
    } catch (error) {
      if (invite !== this.account.invite) return;
      if (!this.roomsLoaded || (error instanceof api.ApiError && error.status === 401)) {
        this.#fail(error);
      }
    }
  }

  #keepInvite(invite: string) {
    const saved = loadAccount();
    if (saved?.userId === this.account.userId && saved.invite !== invite) {
      saveAccount({ ...saved, invite });
    }
  }

  title(name = this.roomName) {
    return this.rooms.find((room) => room.name === name)?.title || name || "";
  }

  setInvite(invite: string, rooms = this.pendingRooms) {
    this.account = { ...this.account, invite };
    this.rejected = undefined;
    saveAccount(this.account);
    this.changed();
    void this.refreshRooms();
    void this.acceptRooms(rooms);
  }

  async unlock(room: string, password: string) {
    const { room: owner, room_key } = await api.unlockRoom(this.account, room, password);
    saveRoomKeys({ ...loadRoomKeys(), [owner]: room_key });
    await this.refreshRooms();
  }

  /** The code is kept until the server accepts or refuses it. */
  async acceptRooms(code = this.pendingRooms) {
    this.pendingRooms = code;
    this.#retryRooms = false;
    if (!code) return;
    try {
      await api.acceptRoomInvite(this.account, code);
      this.pendingRooms = undefined;
      await this.refreshRooms();
    } catch (failure) {
      if (!(failure instanceof api.ApiError)) throw failure;
      if (failure.code === "invalid room invite") this.pendingRooms = undefined;
      this.#retryRooms = failure.status === 0;
      if (failure.status !== 0 && failure.status !== 401) this.setNotice(failure.message);
    }
  }

  #forgetSelfInRoom() {
    // On another device the same account is still in the room.
    if (!this.roomName || this.status === "elsewhere") return;
    this.#justLeft = this.roomName;
    this.rooms = withoutPerson(this.rooms, this.roomName, this.account.name);
  }

  async join(name: string) {
    const attempt = ++this.#attempt;
    this.#forgetSelfInRoom();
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
    if (this.room) this.#cue("self_left");
    this.#attempt += 1;
    this.#forgetSelfInRoom();
    this.status = "lobby";
    this.roomName = undefined;
    this.changed();
    await this.#close();
    void this.refreshRooms();
  }

  async signOut() {
    await this.leave();
    for (const { url } of this.#avatars.values()) URL.revokeObjectURL(url);
    this.#avatars.clear();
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
    return api.fetchToken(this.account, name, keys[name] ?? (parent && keys[parent]));
  }

  async #connect(name: string, attempt: number) {
    const { token, livekit_url } = await this.#fetchToken(name);
    if (attempt !== this.#attempt) return;
    this.#token = token;
    this.#receiving = new Set();
    const room = new Room({
      adaptiveStream: false,
      audioOutput: { deviceId: this.preferences.speaker },
    });
    this.#bind(room);
    await room.connect(livekit_url, token, { autoSubscribe: false });
    if (attempt !== this.#attempt) return void room.disconnect();
    this.room = room;
    this.#cue(this.status === "reconnecting" ? "connection_restored" : "self_joined");
    this.status = "connected";
    for (const participant of room.remoteParticipants.values()) this.#onParticipant(participant);
    this.changed();
    void this.#publishState(room);
    void this.#publishAvatar(room);
    void this.loadHistory();
    void this.refreshRooms();
    void this.#watchSpeakers(room);
    await this.#syncMicrophone();
  }

  isSpeaking(person: Participant) {
    return person.isSpeaking || this.#speakers.has(person.identity);
  }

  /** The server only reports louder voices, so the ring also follows the measured audio. */
  async #watchSpeakers(room: Room) {
    this.#speakers = new Speakers();
    while (this.room === room) {
      const people = [room.localParticipant, ...room.remoteParticipants.values()];
      const levels = await Promise.all(
        people.map(async (person): Promise<[string, number]> => {
          const track = person.getTrackPublication(Track.Source.Microphone)?.audioTrack;
          const audible = person.isMicrophoneEnabled && track;
          const report = audible ? await track.getRTCStatsReport().catch(() => undefined) : undefined;
          return [person.identity, voiceLevel(report)];
        }),
      );
      if (this.room !== room) return;
      if (this.#speakers.update(levels, performance.now())) this.changed();
      await new Promise((resolve) => setTimeout(resolve, SPEAKERS_POLL_MS));
    }
  }

  #captureOptions(): AudioCaptureOptions {
    const { microphone, noise, echoCancellation } = this.preferences;
    return {
      deviceId: microphone ?? "default",
      noiseSuppression: noise === "reduced",
      echoCancellation,
      autoGainControl: onPhone,
    };
  }

  get silent() {
    return this.muted || (this.preferences.pushToTalk && !this.talking);
  }

  #microphone() {
    return this.room?.localParticipant.getTrackPublication(Track.Source.Microphone)?.audioTrack as
      | LocalAudioTrack
      | undefined;
  }

  #onMicrophone(work: () => Promise<void>) {
    this.#microphoneWork = this.#microphoneWork.then(work).finally(() => this.changed());
    return this.#microphoneWork;
  }

  #syncMicrophone() {
    return this.#onMicrophone(async () => {
      const room = this.room;
      if (!room) return;
      const track = this.#microphone();
      try {
        if (track) await (this.silent ? track.mute() : track.unmute());
        else if (!this.muted) await this.#publishMicrophone(room);
        this.listenOnly = false;
      } catch (error) {
        if (room !== this.room) return;
        console.warn("could not open the microphone", error);
        this.listenOnly = true;
        this.notice =
          "Sem acesso ao microfone: você só está ouvindo. Libere nas permissões do navegador.";
      }
    });
  }

  async #publishMicrophone(room: Room) {
    const [created] = await room.localParticipant.createTracks({ audio: this.#captureOptions() });
    const track = created as LocalAudioTrack;
    try {
      await this.#attachVoice(track);
      if (this.silent) await track.mute();
      if (room === this.room) return void (await room.localParticipant.publishTrack(track));
    } catch (error) {
      track.stop();
      throw error;
    }
    track.stop();
  }

  async #attachVoice(track: LocalAudioTrack) {
    this.#voice = undefined;
    this.meter.show(undefined);
    const { noise } = this.preferences;
    if (noise === "off") return track.stopProcessor();
    const voice = new Voice(
      { threshold: this.#threshold, enhanced: noise === "enhanced" },
      {
        onReading: (reading) => {
          if (voice === this.#voice) this.meter.show(reading);
        },
        onFail: (reason) => {
          if (voice === this.#voice) this.#onVoiceFailed(reason);
        },
      },
    );
    this.#voice = voice;
    await track.setProcessor(voice);
  }

  #onVoiceFailed(reason: Failure) {
    this.#voice = undefined;
    if (this.preferences.noise !== "enhanced") {
      this.setNotice("A porta de ruído não funciona neste navegador.");
      return;
    }
    this.setNotice(
      reason === "slow"
        ? "Este aparelho não acompanhou a supressão reforçada e passou para a reduzida. Dá para voltar nas Configurações."
        : "Não deu para carregar a supressão reforçada, então está na reduzida. Dá para voltar nas Configurações.",
    );
    void this.applyMicrophone({ noise: "reduced" });
  }

  get #threshold() {
    return this.preferences.gate ? this.preferences.gateDb : null;
  }

  setGate(change: Partial<Pick<Preferences, "gate" | "gateDb">>) {
    this.updatePreferences(change);
    this.#voice?.setThreshold(this.#threshold);
  }

  setPushToTalk(pushToTalk: boolean) {
    this.talking = false;
    this.updatePreferences({ pushToTalk });
    void this.#syncMicrophone();
  }

  talk(pressed: boolean) {
    if (!this.preferences.pushToTalk) return;
    clearTimeout(this.#release);
    const apply = () => {
      this.talking = pressed;
      this.changed();
      void this.#syncMicrophone();
    };
    if (pressed) apply();
    else this.#release = setTimeout(apply, TALK_RELEASE_MS);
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
      if (this.status === "connected") this.#cue("connection_lost");
      this.status = "reconnecting";
    });
    room.registerByteStreamHandler("file", (reader, sender) => {
      if (this.room === room) void this.#receiveFile(reader, sender.identity);
    });
    room
      .on(
        RoomEvent.ParticipantConnected,
        current((p: RemoteParticipant) => {
          this.#onParticipant(p);
          this.#cue("peer_joined");
        }),
      )
      .on(
        RoomEvent.ParticipantDisconnected,
        current((p: RemoteParticipant) => {
          if (this.watching === p.identity) this.watching = undefined;
          this.#cue("peer_left");
        }),
      )
      .on(
        RoomEvent.TrackPublished,
        current((publication: RemoteTrackPublication, p: RemoteParticipant) => {
          this.#onPublication(publication, p);
          if (publication.source === Track.Source.ScreenShare) this.#cue("share_started");
        }),
      )
      .on(
        RoomEvent.TrackUnpublished,
        current((publication: RemoteTrackPublication, p: RemoteParticipant) => {
          if (publication.source !== Track.Source.ScreenShare) return;
          if (this.watching === p.identity) this.watching = undefined;
          this.#cue("share_stopped");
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
          if (this.status === "reconnecting") this.#cue("connection_restored");
          this.status = "connected";
        }),
      )
      .on(
        RoomEvent.DataReceived,
        current((payload, sender, _kind, topic, _encryption, identity) => {
          if (sender || !identity) this.#onData(payload, sender, topic);
        }),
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
    if (this.status === "connected") this.#cue("connection_lost");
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

  toggleRoomExpanded(name: string) {
    const { expandedRooms } = this.preferences;
    this.updatePreferences({
      expandedRooms: expandedRooms.includes(name)
        ? expandedRooms.filter((room) => room !== name)
        : [...expandedRooms, name],
    });
  }

  applyMicrophone(change: Partial<Preferences>) {
    this.updatePreferences(change);
    return this.#onMicrophone(async () => {
      const track = this.#microphone();
      if (!track) return;
      try {
        await track.restartTrack(this.#captureOptions());
        if ("noise" in change) await this.#attachVoice(track);
      } catch (error) {
        console.warn("could not switch the microphone", error);
        this.notice = "Não deu para usar esse microfone. Escolha outro.";
      }
    });
  }

  async setSpeaker(speaker?: string) {
    this.updatePreferences({ speaker });
    try {
      await this.room?.switchActiveDevice("audiooutput", speaker ?? "");
    } catch (error) {
      console.warn("could not switch the speaker", error);
      this.setNotice("Não deu para usar essa saída de som. Escolha outra.");
    }
  }

  async toggleMuted() {
    if (this.deafened) {
      this.#mutedBeforeDeafen = false;
      this.toggleDeafened();
      return;
    }
    this.muted = this.listenOnly ? false : !this.muted;
    void playCue(this.muted ? "muted" : "unmuted", this.preferences.speaker);
    this.changed();
    await this.#syncMicrophone();
  }

  toggleDeafened() {
    this.deafened = !this.deafened;
    if (this.deafened) this.#mutedBeforeDeafen = this.muted;
    this.muted = this.deafened || this.#mutedBeforeDeafen;
    void playCue(this.deafened ? "deafened" : "undeafened", this.preferences.speaker);
    void this.#syncMicrophone();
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
    const { identity } = participant;
    const key = `${identity}:${version}`;
    if (this.#avatars.get(identity)?.version === version || this.#loadingAvatars.has(key)) return;
    this.#loadingAvatars.add(key);
    try {
      const { picture } = await api.avatar(this.#token, identity, version);
      const current = this.room?.getParticipantByIdentity(identity)?.attributes[AVATAR];
      if (current !== version) return;
      const previous = this.#avatars.get(identity);
      this.#avatars.set(identity, { version, url: URL.createObjectURL(picture) });
      if (previous) URL.revokeObjectURL(previous.url);
      this.changed();
    } catch (error) {
      console.warn("could not load a picture", error);
    } finally {
      this.#loadingAvatars.delete(key);
    }
  }

  async #publishAvatar(room: Room) {
    try {
      const { version } = await api.avatar(this.#token, this.account.userId);
      if (version) await this.#setAvatarVersion(room, version);
    } catch (error) {
      if (!(error instanceof api.ApiError && error.status === 404)) {
        console.warn("could not publish the picture", error);
      }
    }
  }

  async #setAvatarVersion(room: Room, version: string) {
    await room.localParticipant.setAttributes({ [AVATAR]: version });
    await this.#loadAvatar(room.localParticipant);
    this.changed();
  }

  async setAvatar(file?: File) {
    const room = this.room;
    if (!room) return;
    try {
      if (file) {
        const picture = await shrink(file);
        const { version } = await this.#withToken((token) => api.uploadAvatar(token, picture));
        await this.#setAvatarVersion(room, version);
      } else {
        await this.#withToken((token) => api.deleteAvatar(token));
        await this.#setAvatarVersion(room, "");
      }
    } catch (error) {
      if (error instanceof api.ApiError) throw error;
      console.warn("could not change the picture", error);
      throw new Error("Não deu para usar essa imagem. Escolha outra.");
    }
  }

  avatarOf(participant: Participant) {
    const avatar = this.#avatars.get(participant.identity);
    return avatar?.version === participant.attributes[AVATAR] ? avatar?.url : undefined;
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
        if (typeof post.id !== "string") break;
        this.#add([webhookItem(post)]);
        this.#cue("integration_post");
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
        at: validTime(sent_at_unix_ms),
        saved: saved === true,
      },
    ]);
    if (!document.hasFocus()) this.#cue("chat_message");
  }

  async #withToken<T>(call: (token: string) => Promise<T>): Promise<T> {
    const attempt = this.#attempt;
    try {
      return await call(this.#token);
    } catch (error) {
      const name = this.roomName;
      const expired = error instanceof api.ApiError && error.status === 401;
      if (!expired || !name || attempt !== this.#attempt) throw error;
      const { token } = await this.#fetchToken(name);
      if (attempt === this.#attempt) this.#token = token;
      return call(token);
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
            at: validTime(message.sent_at_unix_ms),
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
    const room = this.room;
    const name = this.roomName;
    if (!name || !room || item.kind !== "text") return;
    try {
      if (item.saved) await this.#withToken((token) => api.deleteChat(token, name, item.id));
      await room.localParticipant.publishData(encode({ id: item.id }), {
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
    reader: { info: { name: string; size?: number } } & AsyncIterable<Uint8Array>,
    sender: string,
  ) {
    const { size, name } = reader.info;
    const refuse = () => void reader[Symbol.asyncIterator]().return?.();
    if (!size || size > MAX_FILE_BYTES) return refuse();
    const id = crypto.randomUUID();
    const receiving = this.#receiving;
    const failed = receiving.size >= MAX_RECEIVES;
    const mime = safeMime(name);
    const transfer = {
      id,
      name: name.slice(0, 120),
      size,
      progress: 0,
      image: mime.startsWith("image/"),
      failed,
    };
    this.#add([this.#fileItem(transfer, sender)]);
    if (failed) return refuse();
    receiving.add(id);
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
    } finally {
      receiving.delete(id);
    }
  }
}

async function shrink(file: File): Promise<Blob> {
  const image = await createImageBitmap(file);
  const scale = Math.min(1, AVATAR_PX / Math.min(image.width, image.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(image.width * scale);
  canvas.height = Math.round(image.height * scale);
  canvas.getContext("2d")?.drawImage(image, 0, 0, canvas.width, canvas.height);
  image.close();
  return new Promise((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob ? resolve(blob) : reject(new Error("empty picture"))),
      "image/webp",
      0.9,
    ),
  );
}

function webhookItem(post: WebhookPost): Item {
  return {
    kind: "webhook",
    id: `webhook-${post.id}`,
    sender: `webhook-${post.name}`,
    name: post.name,
    at: validTime(post.sent_at_unix_ms),
    post,
  };
}
