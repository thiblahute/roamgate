/**
 * How loud the microphone is, measured where the page takes its samples,
 * so the microphone shows that it hears the user from the first word,
 * before the server answers (dictation.ts). The same scale as the Android
 * app's bubble (its core/src/level.rs): every 100 ms, the RMS in dBFS
 * mapped linearly from FLOOR_DB (0: silence, room noise) to CEILING_DB
 * (1: a voice close to the microphone). It rises at once and falls
 * slowly, so a voice reads as a steady glow rather than a flicker.
 */

/** One reading per window. */
export const WINDOW_SECONDS = 0.1;
/** Below this the level is 0: a quiet room, the hiss of the microphone. */
export const FLOOR_DB = -55;
/** From this the level is 1: a voice close to the microphone. */
export const CEILING_DB = -18;
/** How much of the last level is kept when the sound falls. */
export const RELEASE = 0.6;

export class VoiceLevel {
  private readonly window: number;
  private sumSquares = 0;
  private count = 0;
  private shown = 0;

  constructor(sampleRate: number) {
    this.window = Math.max(1, Math.round(sampleRate * WINDOW_SECONDS));
  }

  /**
   * Takes samples (-1 to 1); gives the level when a window is complete
   * (the last one, when they complete several).
   */
  push(samples: Float32Array): number | undefined {
    let level: number | undefined;
    for (const sample of samples) {
      this.sumSquares += sample * sample;
      this.count += 1;
      if (this.count < this.window) continue;
      const rms = Math.sqrt(this.sumSquares / this.count);
      this.sumSquares = 0;
      this.count = 0;
      const db = rms > 0 ? 20 * Math.log10(rms) : -Infinity;
      const raw = Math.min(
        1,
        Math.max(0, (db - FLOOR_DB) / (CEILING_DB - FLOOR_DB)),
      );
      this.shown =
        raw >= this.shown ? raw : Math.max(raw, this.shown * RELEASE);
      level = this.shown;
    }
    return level;
  }
}
