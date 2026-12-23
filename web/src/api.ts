import type { WebhookPost } from "./text.ts";

export type RoomSummary = {
  name: string;
  title?: string;
  participants: string[];
  participant_count: number;
  locked?: boolean;
  unlocked?: boolean;
  parent?: string;
  voice?: { muted?: boolean; deafened?: boolean }[];
};

export type ChatMessage = {
  id: string;
  sender: string;
  sent_at_unix_ms: number;
  text: string;
  saved?: boolean;
};

export type ChatHistory = {
  messages: { message: ChatMessage; sender_id: string }[];
  has_more: boolean;
  webhook_posts?: WebhookPost[];
};

export type Device = {
  id: string;
  current: boolean;
  last_name: string;
  last_used_unix_ms: number;
};

export type Account = {
  userId: string;
  deviceSecret: string;
  name: string;
  invite: string;
};

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
  ) {
    super(describe(status, code));
  }
}

function describe(status: number, code: string): string {
  switch (code) {
    case "invalid invite code":
      return "Esse convite não vale. Confira ou peça um novo para quem cuida do servidor.";
    case "invalid device secret":
    case "account_required":
      return "Este navegador foi desvinculado da sua conta.";
    case "invalid recovery code":
      return "Esse código não vale: ele já foi usado, expirou ou está errado.";
    case "invalid room password":
      return "Senha da sala incorreta.";
    case "invalid room invite":
      return "As salas deste convite não estão mais disponíveis: o prazo acabou ou a senha mudou.";
    case "room_locked":
      return "Esta sala tem senha.";
    case "room not found":
      return "Esta sala não existe mais.";
  }
  if (status === 0) return "Sem conexão com o servidor.";
  if (status === 429) return "Muitas tentativas. Espere um pouco e tente de novo.";
  return "O servidor não respondeu como esperado. Tente de novo.";
}

type Options = { method?: string; body?: unknown; headers?: Record<string, string> };

async function send(path: string, { method, body, headers }: Options): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(path, {
      method: method ?? (body === undefined ? "GET" : "POST"),
      headers:
        body === undefined || body instanceof Blob
          ? headers
          : { "content-type": "application/json", ...headers },
      body: body instanceof Blob ? body : body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(15_000),
    });
  } catch {
    throw new ApiError(0, "network");
  }
  if (!response.ok) {
    const error = await response.json().catch(() => ({}));
    throw new ApiError(response.status, String(error?.error ?? ""));
  }
  return response;
}

const json = async <T>(path: string, options: Options = {}): Promise<T> =>
  (await send(path, options)).json() as Promise<T>;

const bearer = (token: string) => ({ authorization: `Bearer ${token}` });

export const register = (invite: string, name: string) =>
  json<{ user_id: string; device_secret: string; recovery_code: string }>("/account/register", {
    body: { invite_code: invite, client_id: crypto.randomUUID(), display_name: name },
  });

export const recover = (invite: string, code: string, name: string) =>
  json<{ user_id: string; device_secret: string; recovery_code: string }>("/account/recover", {
    body: { invite_code: invite, code, display_name: name },
  });

export const linkDevice = (invite: string, code: string) =>
  json<{ user_id: string; device_secret: string; display_name: string }>("/account/link", {
    body: { invite_code: invite, code },
  });

export const devices = (account: Account, unlink?: string) =>
  json<{ devices: Device[]; new_code?: string }>("/account/devices", {
    body: { device_secret: account.deviceSecret, unlink },
  });

export const newRecoveryCode = (account: Account) =>
  json<{ recovery_code: string }>("/account/recovery-code", {
    body: { device_secret: account.deviceSecret },
  });

export const personalHook = (account: Account) =>
  json<{ path: string }>("/personal-hook", {
    body: { invite_code: account.invite, device_secret: account.deviceSecret },
  });

export const listRooms = async (account: Account, keys: Record<string, string>) => {
  const headers: Record<string, string> = {
    "x-invite-code": account.invite,
    "x-device-secret": account.deviceSecret,
  };
  const encoded = Object.entries(keys).map(([room, key]) => `${room}=${key}`);
  if (encoded.length) headers["x-room-keys"] = encoded.join(",");
  return (await json<{ rooms: RoomSummary[] }>("/rooms", { headers })).rooms;
};

export const unlockRoom = (account: Account, room: string, password: string) =>
  json<{ room: string; room_key: string }>(`/rooms/${room}/unlock`, {
    body: { invite_code: account.invite, password, device_secret: account.deviceSecret },
  });

export const createRoomInvite = (account: Account, rooms: string[]) =>
  json<{ code: string }>("/room-invites", {
    body: { device_secret: account.deviceSecret, rooms },
  });

export const acceptRoomInvite = (account: Account, code: string) =>
  json<{ rooms: string[] }>("/room-invites/accept", {
    body: { invite_code: account.invite, device_secret: account.deviceSecret, code },
  });

export const fetchToken = (account: Account, room: string, key?: string) =>
  json<{ token: string; livekit_url: string }>("/token", {
    body: {
      display_name: account.name,
      room,
      invite_code: account.invite,
      device_secret: account.deviceSecret,
      room_key: key,
    },
  });

export const chatHistory = (token: string, room: string, before?: string) =>
  json<ChatHistory>(`/rooms/${room}/chat${before ? `?before=${before}` : ""}`, {
    headers: bearer(token),
  });

export const saveChat = (token: string, room: string, message: ChatMessage) =>
  json<ChatMessage>(`/rooms/${room}/chat`, {
    headers: bearer(token),
    body: { id: message.id, text: message.text, sent_at_unix_ms: message.sent_at_unix_ms },
  });

export const deleteChat = (token: string, room: string, id: string) =>
  send(`/rooms/${room}/chat/${id}`, { method: "DELETE", headers: bearer(token) });

export const avatar = async (token: string, identity: string, version?: string) => {
  const query = version ? `?v=${version}` : "";
  const response = await send(`/avatar/${identity}${query}`, { headers: bearer(token) });
  return {
    picture: await response.blob(),
    version: response.headers.get("etag")?.replaceAll('"', ""),
  };
};

export const uploadAvatar = (token: string, picture: Blob) =>
  json<{ version: string }>("/avatar", { method: "PUT", headers: bearer(token), body: picture });

export const deleteAvatar = (token: string) =>
  send("/avatar", { method: "DELETE", headers: bearer(token) });
