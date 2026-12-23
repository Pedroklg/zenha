const files = import.meta.glob<string>("./cues/*.mp3", {
  query: "?url",
  import: "default",
  eager: true,
});

export type Cue =
  | "muted"
  | "unmuted"
  | "deafened"
  | "undeafened"
  | "self_joined"
  | "self_left"
  | "peer_joined"
  | "peer_left"
  | "integration_post"
  | "share_started"
  | "share_stopped"
  | "chat_message"
  | "connection_lost"
  | "connection_restored";

export const canPickSpeaker = "setSinkId" in HTMLMediaElement.prototype;

export async function playCue(cue: Cue, speaker = "") {
  const audio = new Audio(files[`./cues/${cue}.mp3`]);
  try {
    if (canPickSpeaker) await audio.setSinkId(speaker);
  } catch (error) {
    console.warn("the chosen speaker is gone, using the default one", error);
  }
  await audio.play().catch(() => {});
}
