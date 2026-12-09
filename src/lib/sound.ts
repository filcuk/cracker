// Alert sounds, played in a webview (the widget for real alerts, Settings for
// tests). Bundled files are in static/sounds/ (supplied by the maintainer).
import { readCustomSound, type SoundSettings } from "#lib/api.ts";

export const SOUNDS = [
  { id: "soft-chime", label: "Soft chime" },
  { id: "glass-tap", label: "Glass tap" },
  { id: "water-droplet", label: "Water droplet" },
] as const;

const MIME: Record<string, string> = {
  mp3: "audio/mpeg",
  wav: "audio/wav",
  ogg: "audio/ogg",
  oga: "audio/ogg",
  flac: "audio/flac",
  m4a: "audio/mp4",
};

/** Plays the chosen sound; rejects if it can't be loaded or played. */
export async function playSound(sound: SoundSettings): Promise<void> {
  let url: string;
  let blob = false;
  if (sound.choice === "custom") {
    if (!sound.customFile) throw new Error("Choose a sound file first.");
    const bytes = await readCustomSound();
    const ext = sound.customFile.split(".").pop()?.toLowerCase() ?? "";
    url = URL.createObjectURL(new Blob([bytes], { type: MIME[ext] ?? "" }));
    blob = true;
  } else {
    const id = SOUNDS.find((s) => s.id === sound.choice)?.id ?? SOUNDS[0].id;
    url = `/sounds/${id}.mp3`;
  }
  const audio = new Audio(url);
  audio.volume = Math.min(Math.max(sound.volume, 0), 100) / 100;
  const revoke = () => blob && URL.revokeObjectURL(url);
  audio.addEventListener("ended", revoke, { once: true });
  audio.addEventListener("error", revoke, { once: true });
  try {
    await audio.play();
  } catch (e) {
    revoke(); // play() can reject (autoplay, decoding) without an `error` event
    throw e;
  }
}
