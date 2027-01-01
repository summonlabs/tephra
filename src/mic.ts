// The microphone, as pieces of sound at the rate the speech models want.

/** The model wants 16,000 samples a second. */
export const RATE = 16_000;
export const PIECE = 1024;

export const joined = (parts: Float32Array[]) => {
  const all = new Float32Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) { all.set(p, at); at += p.length; }
  return all;
};

/** Turns sound of any rate into pieces of PIECE samples at the model's rate. Each sample is the mean of those it stands for. */
function resampled(rate: number): (sound: Float32Array) => Float32Array[] {
  if (rate === RATE) return (sound) => [sound.slice()];
  const step = rate / RATE;
  let piece = new Float32Array(PIECE), at = 0, sum = 0, n = 0, place = 0;
  return (sound) => {
    const out: Float32Array[] = [];
    for (const x of sound) {
      sum += x; n++; place++;
      if (place < step) continue;
      place -= step;
      piece[at++] = sum / n;
      sum = n = 0;
      if (at === PIECE) { out.push(piece); piece = new Float32Array(PIECE); at = 0; }
    }
    return out;
  };
}

/** Who gets the sound, and what is done if the microphone is unplugged, can change while it is open, so that no word is lost. */
export type Mic = { hear: (sound: Float32Array) => void; gone: () => void; close(): void };

export async function openMic(hear: Mic["hear"], gone: Mic["gone"] = () => {}): Promise<Mic> {
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1 } });
  let context = new AudioContext({ sampleRate: RATE }), from: MediaStreamAudioSourceNode;
  // Some browsers take a microphone only at its own rate. The sound is then brought to the model's rate.
  try { from = context.createMediaStreamSource(stream); } catch { context.close(); context = new AudioContext(); from = context.createMediaStreamSource(stream); }
  context.resume();
  const pieces = resampled(context.sampleRate), ear = context.createScriptProcessor(PIECE, 1, 1);
  let open = true;
  const mic: Mic = {
    hear, gone,
    close() { if (!open) return; open = false; ear.onaudioprocess = null; stream.getTracks().forEach((t) => { t.onended = null; t.stop(); }); context.close(); },
  };
  ear.onaudioprocess = (e) => { for (const sound of pieces(e.inputBuffer.getChannelData(0))) mic.hear(sound); };
  stream.getTracks().forEach((t) => (t.onended = () => mic.gone()));
  from.connect(ear);
  ear.connect(context.destination);
  return mic;
}
