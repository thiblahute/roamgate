import { describe, expect, test } from "bun:test";
import { CEILING_DB, FLOOR_DB, RELEASE, VoiceLevel } from "./voiceLevel";

const RATE = 16000;
const WINDOW = RATE / 10;

/** A window of a sine at `db` dBFS (RMS). */
const tone = (db: number, samples = WINDOW) => {
  const amplitude = 10 ** (db / 20) * Math.SQRT2;
  return Float32Array.from(
    { length: samples },
    (_, i) => amplitude * Math.sin((2 * Math.PI * 440 * i) / RATE),
  );
};

describe("the page microphone's level", () => {
  test("silence and room noise read 0, a close voice 1", () => {
    expect(new VoiceLevel(RATE).push(new Float32Array(WINDOW))).toBe(0);
    expect(new VoiceLevel(RATE).push(tone(FLOOR_DB - 5))).toBe(0);
    expect(new VoiceLevel(RATE).push(tone(CEILING_DB + 3))).toBe(1);
    const middle = new VoiceLevel(RATE).push(tone((FLOOR_DB + CEILING_DB) / 2));
    expect(middle).toBeCloseTo(0.5, 1);
  });

  test("one reading per 100 ms window, none before a window is full", () => {
    const meter = new VoiceLevel(RATE);
    expect(meter.push(tone(-30, WINDOW - 1))).toBeUndefined();
    expect(meter.push(tone(-30, 1))).toBeGreaterThan(0);
  });

  test("it rises at once and falls slowly", () => {
    const meter = new VoiceLevel(RATE);
    expect(meter.push(tone(CEILING_DB + 3))).toBe(1);
    expect(meter.push(new Float32Array(WINDOW))).toBeCloseTo(RELEASE, 5);
    expect(meter.push(new Float32Array(WINDOW))).toBeCloseTo(RELEASE ** 2, 5);
    expect(meter.push(tone(CEILING_DB + 3))).toBe(1);
  });

  test("the window follows the sample rate", () => {
    const meter = new VoiceLevel(48000);
    expect(meter.push(tone(-30, 4799))).toBeUndefined();
    expect(meter.push(tone(-30, 1))).toBeGreaterThan(0);
  });
});
